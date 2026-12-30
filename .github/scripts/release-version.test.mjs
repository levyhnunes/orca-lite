import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  analyzeTag,
  applyVersion,
  buildReleaseNotes,
  compareSemver,
  computeFileSha256,
  parseConventionalCommit,
  parseSemver,
  parseVersionTag,
  patchCargoTomlVersion,
  patchHomebrewCask,
  readCargoTomlVersion,
} from "./release-version.mjs";

const SCRIPT_PATH = resolve(fileURLToPath(new URL("./release-version.mjs", import.meta.url)));

function createTempRepo({ version = "0.1.0" } = {}) {
  const dir = mkdtempSync(join(tmpdir(), "orca-lite-release-test-"));
  execFileSync("git", ["init", "-b", "main"], { cwd: dir, stdio: "ignore" });
  execFileSync("git", ["config", "user.name", "Test Bot"], { cwd: dir, stdio: "ignore" });
  execFileSync("git", ["config", "user.email", "bot@example.com"], { cwd: dir, stdio: "ignore" });

  mkdirSync(join(dir, "Casks"), { recursive: true });
  writeFileSync(
    join(dir, "Casks", "orca-lite.rb"),
    [
      'cask "orca-lite" do',
      `  version "${version}"`,
      `  sha256 "${"0".repeat(64)}"`,
      "",
      '  url "https://github.com/levyhnunes/orca-lite/releases/download/v#{version}/Orca.Lite_#{version}_aarch64.dmg"',
      '  app "Orca Lite.app"',
      "end",
      "",
    ].join("\n"),
    "utf8"
  );
  writeFileSync(
    join(dir, "Cargo.toml"),
    [
      "[package]",
      'name = "orca-lite"',
      `version = "${version}"`,
      'edition = "2021"',
      "",
      "[dependencies]",
      'serde = { version = "1", features = ["derive"] }',
      'tokio = { version = "1", features = ["time"] }',
      "",
    ].join("\n"),
    "utf8"
  );

  return dir;
}

function gitCommit(cwd, subject, body = "") {
  const file = join(cwd, "README.md");
  writeFileSync(file, `${subject}\n${Date.now()}-${Math.random()}\n`, "utf8");
  execFileSync("git", ["add", "."], { cwd, stdio: "ignore" });
  const args = ["commit", "-m", subject];
  if (body) {
    args.push("-m", body);
  }
  execFileSync("git", args, { cwd, stdio: "ignore" });
  return execFileSync("git", ["rev-parse", "HEAD"], { cwd, encoding: "utf8" }).trim();
}

function gitTag(cwd, tag) {
  execFileSync("git", ["tag", tag], { cwd, stdio: "ignore" });
}

test("versions and release tags are strict numeric MAJOR.MINOR.PATCH", () => {
  assert.deepEqual(parseSemver("0.1.0"), { major: 0, minor: 1, patch: 0 });
  assert.throws(() => parseSemver("0.1.0-alpha.1"), /Invalid numeric SemVer/);
  assert.throws(() => parseSemver("v0.1.0"), /Invalid numeric SemVer/);

  assert.equal(parseVersionTag("v0.4.0"), "0.4.0");
  for (const tag of ["0.4.0", "v0.4", "v0.4.0-beta.1", "vnext"]) {
    assert.throws(() => parseVersionTag(tag), /Invalid release tag/);
  }

  assert.ok(compareSemver("0.10.0", "0.9.9") > 0);
  assert.ok(compareSemver("0.3.1", "1.0.0") < 0);
  assert.equal(compareSemver("1.2.3", "1.2.3"), 0);
});

test("parseConventionalCommit reads type, scope, breaking changes and release commits", () => {
  const feat = parseConventionalCommit({ subject: "feat(cd): release from tags" });
  assert.equal(feat.type, "feat");
  assert.equal(feat.scope, "cd");
  assert.equal(feat.description, "release from tags");
  assert.equal(feat.breaking, false);

  assert.equal(parseConventionalCommit({ subject: "feat!: drop legacy state" }).breaking, true);
  assert.equal(
    parseConventionalCommit({
      subject: "refactor(store): migrate schema",
      body: "BREAKING CHANGE: state.json v1 is no longer supported",
    }).breaking,
    true
  );
  assert.equal(parseConventionalCommit({ subject: "chore(release): v0.2.0" }).isReleaseCommit, true);
  assert.equal(parseConventionalCommit({ subject: "Merge pull request #1" }).type, null);
});

test("buildReleaseNotes groups commits and includes unsigned macOS and Windows instructions", () => {
  const parsedCommits = [
    { hash: "111111111", subject: "chore(release): v0.1.0" },
    { hash: "222222222", subject: "feat(cd): add automated releases" },
    { hash: "333333333", subject: "fix: resolve Windows path quoting" },
    { hash: "444444444", subject: "docs: add setup notes" },
  ].map(parseConventionalCommit);

  const notes = buildReleaseNotes({
    version: "0.2.0",
    parsedCommits,
    previousTag: "v0.1.0",
  });

  assert.match(notes, /## What's Changed in v0\.2\.0/);
  assert.match(notes, /Changes since `v0\.1\.0`:/);
  assert.match(notes, /### Features\n- \*\*cd\*\*: add automated releases \(`2222222`\)/);
  assert.match(notes, /### Fixes\n- resolve Windows path quoting \(`3333333`\)/);
  assert.match(notes, /### Other Changes\n- add setup notes \(`4444444`\)/);
  assert.doesNotMatch(notes, /chore\(release\)/);
  assert.match(notes, /brew tap levyhnunes\/orca-lite https:\/\/github\.com\/levyhnunes\/orca-lite/);
  assert.match(notes, /brew install --cask orca-lite/);
  assert.match(notes, /xattr -cr "\/Applications\/Orca Lite\.app"/);
  assert.match(notes, /Windows Defender SmartScreen/);
});

test("patchCargoTomlVersion only updates [package] version and preserves dependencies", () => {
  const input = [
    "[package]",
    'name = "orca-lite"',
    'version = "0.1.0"',
    'edition = "2021"',
    "",
    "[build-dependencies]",
    'embed-resource = "3"',
    "",
    "[dependencies]",
    'serde = { version = "1", features = ["derive"] }',
    'version = "9.9.9"',
    "",
  ].join("\n");

  const output = patchCargoTomlVersion(input, "0.2.0");
  assert.match(output, /\[package\]\nname = "orca-lite"\nversion = "0\.2\.0"/);
  assert.match(output, /embed-resource = "3"/);
  assert.match(output, /serde = \{ version = "1", features = \["derive"\] \}/);
  assert.match(output, /\[dependencies\]\nserde = \{ version = "1", features = \["derive"\] \}\nversion = "9\.9\.9"/);

  assert.equal(readCargoTomlVersion(input), "0.1.0");
  assert.equal(readCargoTomlVersion(output.replaceAll("\n", "\r\n")), "0.2.0");
  assert.throws(() => readCargoTomlVersion('[dependencies]\nversion = "1.0.0"\n'), /Could not find/);
});

test("patchHomebrewCask updates version and sha256 and validates inputs", () => {
  const input = [
    'cask "orca-lite" do',
    '  version "0.1.1"',
    `  sha256 "${"0".repeat(64)}"`,
    "",
    '  url "https://github.com/levyhnunes/orca-lite/releases/download/v#{version}/Orca.Lite_#{version}_aarch64.dmg"',
    "end",
    "",
  ].join("\n");

  const nextSha = "a1b2c3d4".repeat(8);
  const output = patchHomebrewCask(input, { version: "0.2.0", sha256: nextSha.toUpperCase() });
  assert.match(output, /  version "0\.2\.0"/);
  assert.match(output, new RegExp(`  sha256 "${nextSha}"`));
  assert.match(output, /Orca\.Lite_#\{version\}_aarch64\.dmg/);

  assert.throws(
    () => patchHomebrewCask(input, { version: "0.2.0", sha256: "not-a-sha" }),
    /Invalid SHA-256 digest/
  );
  assert.throws(
    () => patchHomebrewCask('cask "orca-lite" do\nend\n', { version: "0.2.0", sha256: nextSha }),
    /Could not find version stanza/
  );
});

test("applyVersion updates manifests and optionally updates Homebrew Cask from --dmg-file", () => {
  const dir = createTempRepo({ version: "0.1.0" });
  try {
    applyVersion("0.3.1", { cwd: dir });

    const cargoToml = readFileSync(join(dir, "Cargo.toml"), "utf8");
    assert.match(cargoToml, /\[package\]\nname = "orca-lite"\nversion = "0\.3\.1"/);
    assert.match(cargoToml, /serde = \{ version = "1"/);
    // Without dmgFile/dmgSha256, Cask stays untouched
    assert.match(readFileSync(join(dir, "Casks", "orca-lite.rb"), "utf8"), /version "0\.1\.0"/);

    // With CLI --dmg-file, Cask version and computed SHA-256 are updated
    const fakeDmg = join(dir, "Orca Lite_0.4.0_aarch64.dmg");
    const fakeBytes = Buffer.from("fake-dmg-contents-for-sha256-test");
    writeFileSync(fakeDmg, fakeBytes);
    const expectedSha = createHash("sha256").update(fakeBytes).digest("hex");
    assert.equal(computeFileSha256(fakeDmg), expectedSha);

    execFileSync(
      process.execPath,
      [SCRIPT_PATH, "apply", "0.4.0", "--cwd", dir, "--dmg-file", fakeDmg],
      { encoding: "utf8" }
    );

    const updatedCask = readFileSync(join(dir, "Casks", "orca-lite.rb"), "utf8");
    assert.match(updatedCask, /version "0\.4\.0"/);
    assert.match(updatedCask, new RegExp(`sha256 "${expectedSha}"`));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("analyzeTag takes the version from the tag and the notes from the commits since the last one", () => {
  const dir = createTempRepo();
  try {
    gitCommit(dir, "feat: first feature");
    gitTag(dir, "v0.2.0");
    const first = analyzeTag("v0.2.0", { cwd: dir });
    assert.equal(first.previousTag, null);
    assert.equal(first.version, "0.2.0");
    assert.match(first.notes, /first feature/);

    // The release commit lands on main after the tag.
    gitCommit(dir, "chore(release): v0.2.0");
    gitCommit(dir, "docs: update README");
    gitTag(dir, "v0.10.0");
    gitCommit(dir, "fix: not released yet");

    const second = analyzeTag("v0.10.0", { cwd: dir });
    assert.equal(second.previousTag, "v0.2.0");
    assert.equal(second.commitCount, 2);
    assert.match(second.notes, /update README/);
    assert.doesNotMatch(second.notes, /first feature|not released yet|chore\(release\)/);

    const outFile = join(dir, "github-output.txt");
    execFileSync(
      process.execPath,
      [SCRIPT_PATH, "analyze", "v0.10.0", "--cwd", dir, "--github-output", outFile],
      { encoding: "utf8" }
    );
    const ghOut = readFileSync(outFile, "utf8");
    assert.match(ghOut, /^version=0\.10\.0$/m);
    assert.match(ghOut, /notes<<EOF_notes_/);

    // A version lower than one already released is a typo.
    gitTag(dir, "v0.9.0");
    assert.throws(() => analyzeTag("v0.9.0", { cwd: dir }), /must be higher than .* v0\.10\.0/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

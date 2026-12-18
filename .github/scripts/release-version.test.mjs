import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  analyzeRepository,
  applyVersion,
  buildReleaseNotes,
  bumpSemver,
  determineBump,
  parseConventionalCommit,
  parseSemver,
  patchCargoTomlVersion,
  patchJsonVersion,
} from "./release-version.mjs";

const SCRIPT_PATH = resolve(fileURLToPath(new URL("./release-version.mjs", import.meta.url)));

function createTempRepo({ version = "0.1.0" } = {}) {
  const dir = mkdtempSync(join(tmpdir(), "orca-lite-release-test-"));
  execFileSync("git", ["init", "-b", "main"], { cwd: dir, stdio: "ignore" });
  execFileSync("git", ["config", "user.name", "Test Bot"], { cwd: dir, stdio: "ignore" });
  execFileSync("git", ["config", "user.email", "bot@example.com"], { cwd: dir, stdio: "ignore" });

  mkdirSync(join(dir, "src-tauri"), { recursive: true });
  writeFileSync(
    join(dir, "package.json"),
    `${JSON.stringify({ name: "orca-lite", version }, null, 2)}\n`,
    "utf8"
  );
  writeFileSync(
    join(dir, "src-tauri", "tauri.conf.json"),
    `${JSON.stringify({ productName: "Orca Lite", version }, null, 2)}\n`,
    "utf8"
  );
  writeFileSync(
    join(dir, "src-tauri", "Cargo.toml"),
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

test("parseSemver and bumpSemver enforce strict numeric MAJOR.MINOR.PATCH", () => {
  assert.deepEqual(parseSemver("0.1.0"), { major: 0, minor: 1, patch: 0 });
  assert.equal(bumpSemver("0.1.0", "patch"), "0.1.1");
  assert.equal(bumpSemver("0.1.0", "minor"), "0.2.0");
  assert.equal(bumpSemver("0.2.1", "major"), "1.0.0");
  assert.equal(bumpSemver("0.1.0", "none"), null);

  assert.throws(() => parseSemver("0.1.0-alpha.1"), /Invalid numeric SemVer/);
  assert.throws(() => parseSemver("v0.1.0"), /Invalid numeric SemVer/);
});

test("parseConventionalCommit classifies feat, fix, breaking, and non-releasable commits", () => {
  assert.equal(parseConventionalCommit({ subject: "feat: add release workflow" }).bump, "minor");
  assert.equal(parseConventionalCommit({ subject: "fix(win): quote worktree path" }).bump, "patch");
  assert.equal(parseConventionalCommit({ subject: "feat!: drop legacy state format" }).bump, "major");
  assert.equal(
    parseConventionalCommit({
      subject: "refactor(store): migrate schema",
      body: "BREAKING CHANGE: state.json v1 is no longer supported",
    }).bump,
    "major"
  );

  for (const subject of [
    "chore: update deps",
    "chore(release): v0.2.0",
    "docs: clarify README",
    "ci: cache cargo target",
    "refactor: tidy parser",
    "style: format code",
    "test: add unit tests",
  ]) {
    assert.equal(parseConventionalCommit({ subject }).bump, "none", `Expected none for: ${subject}`);
  }
});

test("determineBump selects highest precedence across multiple commits", () => {
  const minorResult = determineBump([
    { hash: "aaaaaaa", subject: "chore: update docs" },
    { hash: "bbbbbbb", subject: "fix: handle empty diff" },
    { hash: "ccccccc", subject: "feat: add branch filter" },
  ]);
  assert.equal(minorResult.bump, "minor");

  const majorResult = determineBump([
    { hash: "aaaaaaa", subject: "fix: minor tweak" },
    { hash: "bbbbbbb", subject: "feat!: remove old CLI flag" },
    { hash: "ccccccc", subject: "feat: add search" },
  ]);
  assert.equal(majorResult.bump, "major");
});

test("buildReleaseNotes groups commits and includes unsigned macOS and Windows instructions", () => {
  const { parsedCommits } = determineBump([
    { hash: "111111111", subject: "chore(release): v0.1.0" },
    { hash: "222222222", subject: "feat(cd): add automated releases" },
    { hash: "333333333", subject: "fix: resolve Windows path quoting" },
    { hash: "444444444", subject: "docs: add setup notes" },
  ]);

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
    'tauri-build = { version = "2", features = [] }',
    "",
    "[dependencies]",
    'serde = { version = "1", features = ["derive"] }',
    'version = "9.9.9"',
    "",
  ].join("\n");

  const output = patchCargoTomlVersion(input, "0.2.0");
  assert.match(output, /\[package\]\nname = "orca-lite"\nversion = "0\.2\.0"/);
  assert.match(output, /tauri-build = \{ version = "2", features = \[\] \}/);
  assert.match(output, /serde = \{ version = "1", features = \["derive"\] \}/);
  assert.match(output, /\[dependencies\]\nserde = \{ version = "1", features = \["derive"\] \}\nversion = "9\.9\.9"/);
});

test("patchJsonVersion updates version and preserves trailing newline behavior", () => {
  const withNewline = '{\n  "name": "orca-lite",\n  "version": "0.1.0"\n}\n';
  const withoutNewline = '{\n  "name": "orca-lite",\n  "version": "0.1.0"\n}';

  assert.equal(patchJsonVersion(withNewline, "1.2.3").endsWith("\n"), true);
  assert.equal(patchJsonVersion(withoutNewline, "1.2.3").endsWith("\n"), false);
  assert.equal(JSON.parse(patchJsonVersion(withNewline, "1.2.3")).version, "1.2.3");
});

test("applyVersion updates package.json, tauri.conf.json, and Cargo.toml together", () => {
  const dir = createTempRepo({ version: "0.1.0" });
  try {
    applyVersion("0.3.1", { cwd: dir });

    assert.equal(JSON.parse(readFileSync(join(dir, "package.json"), "utf8")).version, "0.3.1");
    assert.equal(
      JSON.parse(readFileSync(join(dir, "src-tauri", "tauri.conf.json"), "utf8")).version,
      "0.3.1"
    );
    const cargoToml = readFileSync(join(dir, "src-tauri", "Cargo.toml"), "utf8");
    assert.match(cargoToml, /\[package\]\nname = "orca-lite"\nversion = "0\.3\.1"/);
    assert.match(cargoToml, /serde = \{ version = "1"/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("analyzeRepository handles initial no-tag baseline, tagged bumps, and non-releasable skips", () => {
  const dir = createTempRepo({ version: "0.1.0" });
  try {
    const firstSha = gitCommit(dir, "chore: initial scaffold");
    gitCommit(dir, "feat: add continuous delivery");

    // No v* tag yet -> starts from package.json (0.1.0) across beforeSha..HEAD
    const initial = analyzeRepository({ cwd: dir, beforeSha: firstSha });
    assert.equal(initial.shouldRelease, true);
    assert.equal(initial.previousTag, null);
    assert.equal(initial.baseVersion, "0.1.0");
    assert.equal(initial.version, "0.2.0");
    assert.equal(initial.tag, "v0.2.0");

    // Simulate release commit & tag v0.2.0
    applyVersion("0.2.0", { cwd: dir });
    gitCommit(dir, "chore(release): v0.2.0");
    execFileSync("git", ["tag", "v0.2.0"], { cwd: dir, stdio: "ignore" });

    // Non-releasable commit after tag -> skip release
    gitCommit(dir, "docs: update README");
    const skipped = analyzeRepository({ cwd: dir });
    assert.equal(skipped.shouldRelease, false);
    assert.equal(skipped.previousTag, "v0.2.0");
    assert.equal(skipped.version, null);

    // Fix commit after tag -> patch bump 0.2.1
    gitCommit(dir, "fix: prevent duplicate tab");
    const patch = analyzeRepository({ cwd: dir });
    assert.equal(patch.shouldRelease, true);
    assert.equal(patch.bump, "patch");
    assert.equal(patch.version, "0.2.1");
    assert.equal(patch.tag, "v0.2.1");

    // Breaking commit -> major bump 1.0.0
    gitCommit(dir, "feat!: new workspace config format");
    const major = analyzeRepository({ cwd: dir });
    assert.equal(major.shouldRelease, true);
    assert.equal(major.bump, "major");
    assert.equal(major.version, "1.0.0");

    // Verify CLI --github-output and --notes-file flags
    const outFile = join(dir, "github-output.txt");
    const notesFile = join(dir, "notes.md");
    execFileSync(
      process.execPath,
      [SCRIPT_PATH, "analyze", "--cwd", dir, "--github-output", outFile, "--notes-file", notesFile],
      { encoding: "utf8" }
    );
    const ghOut = readFileSync(outFile, "utf8");
    assert.match(ghOut, /should_release=true/);
    assert.match(ghOut, /version=1\.0\.0/);
    assert.match(ghOut, /tag=v1\.0\.0/);
    assert.match(ghOut, /notes<<EOF_notes_/);
    assert.match(readFileSync(notesFile, "utf8"), /## What's Changed in v1\.0\.0/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

#!/usr/bin/env node

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { appendFileSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const SEMVER_RE = /^(\d+)\.(\d+)\.(\d+)$/;
const TAG_RE = /^v(\d+)\.(\d+)\.(\d+)$/;
const SHA256_RE = /^[a-f0-9]{64}$/i;
const CONVENTIONAL_HEADER_RE = /^([a-zA-Z0-9_-]+)(?:\(([^)]+)\))?(!)?:\s+(.+)$/;
const BREAKING_FOOTER_RE = /^BREAKING[ -]CHANGE:\s*/m;
const ALL_ZERO_SHA_RE = /^0+$/;

const BUMP_RANK = {
  none: 0,
  patch: 1,
  minor: 2,
  major: 3,
};

export function parseSemver(version) {
  const match = SEMVER_RE.exec(String(version).trim());
  if (!match) {
    throw new Error(`Invalid numeric SemVer version: "${version}" (expected MAJOR.MINOR.PATCH)`);
  }
  return {
    major: Number(match[1]),
    minor: Number(match[2]),
    patch: Number(match[3]),
  };
}

export function bumpSemver(baseVersion, bump) {
  const { major, minor, patch } = parseSemver(baseVersion);
  switch (bump) {
    case "major":
      return `${major + 1}.0.0`;
    case "minor":
      return `${major}.${minor + 1}.0`;
    case "patch":
      return `${major}.${minor}.${patch + 1}`;
    case "none":
      return null;
    default:
      throw new Error(`Unknown bump level: "${bump}"`);
  }
}

export function parseConventionalCommit({ hash = "", subject = "", body = "" }) {
  const trimmedSubject = subject.trim();
  const match = CONVENTIONAL_HEADER_RE.exec(trimmedSubject);

  if (!match) {
    const isBreaking = BREAKING_FOOTER_RE.test(body);
    return {
      hash,
      subject: trimmedSubject,
      body,
      type: null,
      scope: null,
      description: trimmedSubject,
      breaking: isBreaking,
      isReleaseCommit: false,
      bump: isBreaking ? "major" : "none",
    };
  }

  const [, rawType, rawScope, bang, description] = match;
  const type = rawType.toLowerCase();
  const scope = rawScope ? rawScope.trim() : null;
  const isReleaseCommit = type === "chore" && scope === "release";
  const breaking = !isReleaseCommit && (Boolean(bang) || BREAKING_FOOTER_RE.test(body));

  let bump = "none";
  if (!isReleaseCommit) {
    if (breaking) {
      bump = "major";
    } else if (type === "feat") {
      bump = "minor";
    } else if (type === "fix") {
      bump = "patch";
    }
  }

  return {
    hash,
    subject: trimmedSubject,
    body,
    type,
    scope,
    description: description.trim(),
    breaking,
    isReleaseCommit,
    bump,
  };
}

export function determineBump(commits) {
  let highest = "none";
  const parsedCommits = commits.map(parseConventionalCommit);

  for (const commit of parsedCommits) {
    if (BUMP_RANK[commit.bump] > BUMP_RANK[highest]) {
      highest = commit.bump;
    }
  }

  return { bump: highest, parsedCommits };
}

function formatCommitBullet(commit) {
  const scopePrefix = commit.scope ? `**${commit.scope}**: ` : "";
  const shortHash = commit.hash ? ` (\`${commit.hash.slice(0, 7)}\`)` : "";
  return `- ${scopePrefix}${commit.description}${shortHash}`;
}

export function buildReleaseNotes({ version, parsedCommits, previousTag = null }) {
  const relevant = parsedCommits.filter((commit) => !commit.isReleaseCommit);
  const breaking = relevant.filter((commit) => commit.breaking);
  const features = relevant.filter((commit) => !commit.breaking && commit.type === "feat");
  const fixes = relevant.filter((commit) => !commit.breaking && commit.type === "fix");
  const others = relevant.filter(
    (commit) => !commit.breaking && commit.type !== "feat" && commit.type !== "fix"
  );

  const lines = [`## What's Changed in v${version}`];
  if (previousTag) {
    lines.push("", `Changes since \`${previousTag}\`:`);
  }

  const sections = [
    ["Breaking Changes", breaking],
    ["Features", features],
    ["Fixes", fixes],
    ["Other Changes", others],
  ];

  for (const [title, items] of sections) {
    if (items.length === 0) continue;
    lines.push("", `### ${title}`);
    for (const item of items) {
      lines.push(formatCommitBullet(item));
    }
  }

  lines.push(
    "",
    "## Installation (Unsigned Builds)",
    "",
    "These installers are currently unsigned.",
    "",
    "### macOS (Apple Silicon)",
    "",
    "**Homebrew (recommended — clears Gatekeeper quarantine automatically):**",
    "",
    "```bash",
    "brew tap levyhnunes/orca-lite https://github.com/levyhnunes/orca-lite",
    "brew install --cask orca-lite",
    "```",
    "",
    "**Manual `.dmg` install:**",
    "1. Open the `.dmg` and drag **Orca Lite** into **Applications**.",
    "2. If macOS Gatekeeper reports that the app is damaged or from an unidentified developer, clear the quarantine attribute once in Terminal before opening:",
    "",
    "```bash",
    'xattr -cr "/Applications/Orca Lite.app"',
    "```",
    "",
    "### Windows (x64 — `.msi`)",
    "1. Run the `.msi` installer.",
    "2. If Windows Defender SmartScreen displays a warning, click **More info** and then **Run anyway**.",
    "",
    "### Linux (Debian/Ubuntu x64 — `.deb`)",
    "Requires Ubuntu 24.04+ or a distribution with glibc 2.39+. From the download folder:",
    "",
    "```bash",
    `sudo apt install ./Orca.Lite_${version}_amd64.deb`,
    "```",
    ""
  );

  return lines.join("\n");
}

function runGit(args, cwd) {
  return execFileSync("git", args, {
    cwd,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  });
}

function gitCommitExists(sha, cwd) {
  if (!sha || ALL_ZERO_SHA_RE.test(sha)) return false;
  try {
    execFileSync("git", ["cat-file", "-e", `${sha}^{commit}`], {
      cwd,
      stdio: "ignore",
    });
    return true;
  } catch {
    return false;
  }
}

export function findLatestVersionTag(cwd, headRef = "HEAD") {
  const output = runGit(
    ["tag", "--merged", headRef, "--list", "v[0-9]*.[0-9]*.[0-9]*", "--sort=-v:refname"],
    cwd
  );
  for (const line of output.split(/\r?\n/)) {
    const tag = line.trim();
    const match = TAG_RE.exec(tag);
    if (match) {
      return { tag, version: `${match[1]}.${match[2]}.${match[3]}` };
    }
  }
  return null;
}

export function readCommitsInRange(cwd, rangeArgs) {
  const output = runGit(
    ["log", "--format=%H%x1f%s%x1f%b%x1e", ...rangeArgs],
    cwd
  );
  const commits = [];
  for (const rawRecord of output.split("\x1e")) {
    const trimmed = rawRecord.trim();
    if (!trimmed) continue;
    const [hash = "", subject = "", body = ""] = rawRecord.replace(/^\r?\n/, "").split("\x1f");
    if (!hash.trim()) continue;
    commits.push({
      hash: hash.trim(),
      subject: subject.trim(),
      body: body.trim(),
    });
  }
  return commits;
}

export function analyzeRepository({ cwd = process.cwd(), beforeSha = "", headRef = "HEAD" } = {}) {
  const latest = findLatestVersionTag(cwd, headRef);
  let baseVersion;
  let previousTag = null;
  let rangeArgs;

  if (latest) {
    previousTag = latest.tag;
    baseVersion = latest.version;
    rangeArgs = [`${latest.tag}..${headRef}`];
  } else {
    const pkgPath = join(cwd, "package.json");
    const pkg = JSON.parse(readFileSync(pkgPath, "utf8"));
    parseSemver(pkg.version);
    baseVersion = pkg.version;
    if (gitCommitExists(beforeSha, cwd)) {
      rangeArgs = [`${beforeSha}..${headRef}`];
    } else {
      rangeArgs = ["-n", "1", headRef];
    }
  }

  const rawCommits = readCommitsInRange(cwd, rangeArgs);
  const { bump, parsedCommits } = determineBump(rawCommits);
  const nextVersion = bumpSemver(baseVersion, bump);
  const shouldRelease = nextVersion !== null;

  return {
    shouldRelease,
    bump,
    baseVersion,
    previousTag,
    version: nextVersion,
    tag: shouldRelease ? `v${nextVersion}` : null,
    commitCount: rawCommits.length,
    notes: shouldRelease
      ? buildReleaseNotes({
          version: nextVersion,
          parsedCommits,
          previousTag,
        })
      : "",
  };
}

export function patchJsonVersion(content, version) {
  parseSemver(version);
  const hadTrailingNewline = content.endsWith("\n");
  const parsed = JSON.parse(content);
  parsed.version = version;
  return `${JSON.stringify(parsed, null, 2)}${hadTrailingNewline ? "\n" : ""}`;
}

export function patchCargoTomlVersion(content, version) {
  parseSemver(version);
  const lineEnding = content.includes("\r\n") ? "\r\n" : "\n";
  const lines = content.split(/\r?\n/);

  let inPackageSection = false;
  let updated = false;

  for (let i = 0; i < lines.length; i += 1) {
    const trimmed = lines[i].trim();
    if (/^\[/.test(trimmed)) {
      inPackageSection = trimmed === "[package]";
      continue;
    }
    if (inPackageSection && /^version\s*=\s*"[^"]*"/.test(trimmed)) {
      lines[i] = lines[i].replace(/^(\s*version\s*=\s*)"[^"]*"/, `$1"${version}"`);
      updated = true;
      break;
    }
  }

  if (!updated) {
    throw new Error("Could not find [package] version field in Cargo.toml");
  }

  return lines.join(lineEnding);
}

export function computeFileSha256(filePath) {
  return createHash("sha256").update(readFileSync(filePath)).digest("hex");
}

export function patchHomebrewCask(content, { version, sha256 }) {
  parseSemver(version);
  const normalizedSha256 = String(sha256 ?? "").trim().toLowerCase();
  if (!SHA256_RE.test(normalizedSha256)) {
    throw new Error(`Invalid SHA-256 digest for Homebrew Cask: "${sha256}"`);
  }

  let versionUpdated = false;
  let sha256Updated = false;

  const updated = content
    .replace(/^(\s*version\s+)"[^"]*"/m, (_, prefix) => {
      versionUpdated = true;
      return `${prefix}"${version}"`;
    })
    .replace(/^(\s*sha256\s+)"[^"]*"/m, (_, prefix) => {
      sha256Updated = true;
      return `${prefix}"${normalizedSha256}"`;
    });

  if (!versionUpdated) {
    throw new Error("Could not find version stanza in Homebrew Cask");
  }
  if (!sha256Updated) {
    throw new Error("Could not find sha256 stanza in Homebrew Cask");
  }

  return updated;
}

export function applyVersion(version, { cwd = process.cwd(), dmgFile = null, dmgSha256 = null } = {}) {
  parseSemver(version);

  const packageJsonPath = join(cwd, "package.json");
  const tauriConfPath = join(cwd, "src-tauri", "tauri.conf.json");
  const cargoTomlPath = join(cwd, "src-tauri", "Cargo.toml");

  writeFileSync(
    packageJsonPath,
    patchJsonVersion(readFileSync(packageJsonPath, "utf8"), version),
    "utf8"
  );
  writeFileSync(
    tauriConfPath,
    patchJsonVersion(readFileSync(tauriConfPath, "utf8"), version),
    "utf8"
  );
  writeFileSync(
    cargoTomlPath,
    patchCargoTomlVersion(readFileSync(cargoTomlPath, "utf8"), version),
    "utf8"
  );

  const files = [packageJsonPath, tauriConfPath, cargoTomlPath];

  if (dmgFile || dmgSha256) {
    const resolvedSha256 = dmgSha256
      ? String(dmgSha256).trim().toLowerCase()
      : computeFileSha256(resolve(cwd, dmgFile));
    const caskPath = join(cwd, "Casks", "orca-lite.rb");
    writeFileSync(
      caskPath,
      patchHomebrewCask(readFileSync(caskPath, "utf8"), {
        version,
        sha256: resolvedSha256,
      }),
      "utf8"
    );
    files.push(caskPath);
  }

  return {
    version,
    files,
  };
}

function writeGithubOutput(outputPath, values) {
  const lines = [];
  for (const [key, rawValue] of Object.entries(values)) {
    const value = rawValue ?? "";
    if (String(value).includes("\n")) {
      const delimiter = `EOF_${key}_${Date.now()}_${Math.random().toString(36).slice(2, 10)}`;
      lines.push(`${key}<<${delimiter}`, String(value), delimiter);
    } else {
      lines.push(`${key}=${value}`);
    }
  }
  appendFileSync(outputPath, `${lines.join("\n")}\n`, "utf8");
}

function parseCliArgs(argv) {
  const positional = [];
  const flags = {};
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg.startsWith("--")) {
      const key = arg.slice(2);
      const next = argv[i + 1];
      if (next !== undefined && !next.startsWith("--")) {
        flags[key] = next;
        i += 1;
      } else {
        flags[key] = true;
      }
    } else {
      positional.push(arg);
    }
  }
  return { positional, flags };
}

function main(argv) {
  const { positional, flags } = parseCliArgs(argv);
  const [command, ...rest] = positional;
  const cwd = flags.cwd ? resolve(flags.cwd) : process.cwd();

  if (command === "analyze") {
    const result = analyzeRepository({
      cwd,
      beforeSha: typeof flags.before === "string" ? flags.before : "",
      headRef: typeof flags.head === "string" ? flags.head : "HEAD",
    });

    if (typeof flags["notes-file"] === "string" && result.shouldRelease) {
      writeFileSync(resolve(flags["notes-file"]), result.notes, "utf8");
    }

    if (typeof flags["github-output"] === "string") {
      writeGithubOutput(resolve(flags["github-output"]), {
        should_release: result.shouldRelease ? "true" : "false",
        bump: result.bump,
        version: result.version ?? "",
        tag: result.tag ?? "",
        previous_tag: result.previousTag ?? "",
        notes: result.notes,
      });
    }

    process.stdout.write(`${JSON.stringify(result, null, 2)}\n`);
    return;
  }

  if (command === "apply") {
    const version = rest[0];
    if (!version) {
      throw new Error(
        "Usage: release-version.mjs apply <MAJOR.MINOR.PATCH> [--cwd <dir>] [--dmg-file <path> | --dmg-sha256 <hex>]"
      );
    }
    const result = applyVersion(version, {
      cwd,
      dmgFile: typeof flags["dmg-file"] === "string" ? resolve(flags["dmg-file"]) : null,
      dmgSha256: typeof flags["dmg-sha256"] === "string" ? flags["dmg-sha256"] : null,
    });
    process.stdout.write(`${JSON.stringify(result, null, 2)}\n`);
    return;
  }

  throw new Error(
    "Usage: release-version.mjs <analyze [--before <sha>] [--head <ref>] [--notes-file <path>] [--github-output <path>] | apply <version> [--dmg-file <path> | --dmg-sha256 <hex>]> [--cwd <dir>]"
  );
}

const isEntrypoint =
  process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url);

if (isEntrypoint) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    process.stderr.write(`${error instanceof Error ? error.message : String(error)}\n`);
    process.exit(1);
  }
}

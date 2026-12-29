use serde::Serialize;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DiffLimits {
    max_bytes: usize,
    max_lines: usize,
}

const COMPACT_DIFF_LIMITS: DiffLimits = DiffLimits {
    max_bytes: 256 * 1024,
    max_lines: 4_000,
};
const FULL_FILE_DIFF_LIMITS: DiffLimits = DiffLimits {
    max_bytes: 2 * 1024 * 1024,
    max_lines: 25_000,
};
const COMPACT_UNIFIED_CONTEXT: &str = "--unified=3";
const FULL_FILE_UNIFIED_CONTEXT: &str = "--unified=9999999";
const BINARY_SNIFF_BYTES: usize = 8192;
const DEFAULT_COMMIT_LIMIT: u32 = 50;
const MAX_COMMIT_LIMIT: u32 = 200;

fn diff_mode_config(full_file: bool) -> (&'static str, DiffLimits) {
    if full_file {
        (FULL_FILE_UNIFIED_CONTEXT, FULL_FILE_DIFF_LIMITS)
    } else {
        (COMPACT_UNIFIED_CONTEXT, COMPACT_DIFF_LIMITS)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInfo {
    pub path: String,
    pub head: String,
    pub branch: Option<String>,
    pub is_main: bool,
    pub is_detached: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoInfo {
    pub is_git_repo: bool,
    pub current_branch: Option<String>,
    pub worktrees_dir: Option<String>,
    pub worktrees: Vec<WorktreeInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitBranchInfo {
    pub name: String,
    pub short_name: String,
    pub is_remote: bool,
    pub is_current: bool,
    pub remote: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitSyncResult {
    pub message: String,
    pub branches: Vec<GitBranchInfo>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateWorktreeResult {
    pub worktree: WorktreeInfo,
    pub worktrees: Vec<WorktreeInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFileChange {
    pub path: String,
    pub old_path: Option<String>,
    pub status: String,
    pub staged: bool,
    pub unstaged: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitSummary {
    pub hash: String,
    pub short_hash: String,
    pub subject: String,
    pub author: String,
    pub timestamp: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitHistoryPage {
    pub commits: Vec<GitCommitSummary>,
    pub has_more: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitDetail {
    pub hash: String,
    pub body: String,
    pub files: Vec<GitFileChange>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDiffResult {
    pub diff: String,
    pub is_binary: bool,
    pub truncated: bool,
    pub additions: u32,
    pub deletions: u32,
}

fn git_command(cwd: &str, args: &[&str]) -> Command {
    let clean_cwd = crate::store::normalize_path_clean(Path::new(cwd));
    let mut cmd = Command::new("git");
    cmd.current_dir(clean_cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn run_git_output(cwd: &str, args: &[&str]) -> Result<(String, String), String> {
    let output = git_command(cwd, args)
        .output()
        .map_err(|e| format!("Failed to run git: {e}"))?;

    if output.status.success() {
        Ok((
            String::from_utf8_lossy(&output.stdout).to_string(),
            String::from_utf8_lossy(&output.stderr).to_string(),
        ))
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Err(if !stderr.is_empty() { stderr } else { stdout })
    }
}

fn run_git(cwd: &str, args: &[&str]) -> Result<String, String> {
    run_git_output(cwd, args).map(|(stdout, _)| stdout)
}

async fn spawn_git_task<T, F>(label: &'static str, f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    crate::host::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| format!("Git {label} task failed: {e}"))?
}

fn worktrees_base_dir(repo_root: &str) -> PathBuf {
    let root_path = Path::new(repo_root);
    let repo_name = root_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("repo");
    let parent = root_path.parent().unwrap_or(root_path);
    parent.join(format!("{repo_name}.worktrees"))
}

fn parse_porcelain_worktrees(output: &str) -> Vec<WorktreeInfo> {
    let mut worktrees = Vec::new();
    let mut current: Option<WorktreeInfo> = None;

    for line in output.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.trim().is_empty() {
            if let Some(wt) = current.take() {
                worktrees.push(wt);
            }
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("worktree ") {
            if let Some(wt) = current.take() {
                worktrees.push(wt);
            }
            current = Some(WorktreeInfo {
                path: rest.to_string(),
                head: String::new(),
                branch: None,
                is_main: worktrees.is_empty(),
                is_detached: false,
            });
        } else if let Some(wt) = current.as_mut() {
            let trimmed = trimmed.trim();
            if let Some(rest) = trimmed.strip_prefix("HEAD ") {
                wt.head = rest.chars().take(8).collect();
            } else if let Some(rest) = trimmed.strip_prefix("branch ") {
                wt.branch = Some(rest.strip_prefix("refs/heads/").unwrap_or(rest).to_string());
            } else if trimmed == "detached" {
                wt.is_detached = true;
            }
        }
    }

    if let Some(wt) = current {
        worktrees.push(wt);
    }

    worktrees
}

fn normalize_worktree_paths(worktrees: &mut [WorktreeInfo]) {
    for wt in worktrees {
        wt.path = crate::store::normalize_path_clean(Path::new(&wt.path))
            .to_string_lossy()
            .to_string();
    }
}

fn sanitize_branch_folder(branch: &str) -> String {
    branch
        .trim()
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' => c,
            _ => '-',
        })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

pub(crate) fn resolve_git_common_dir(path: &str) -> Option<PathBuf> {
    let base = Path::new(path);
    if !base.is_dir() {
        return None;
    }

    let raw = run_git(
        path,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .or_else(|_| run_git(path, &["rev-parse", "--git-common-dir"]))
    .ok()?;

    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let candidate = PathBuf::from(trimmed);
    let resolved = if candidate.is_absolute() {
        candidate
    } else {
        base.join(candidate)
    };

    let canonical = crate::store::normalize_path_clean(&resolved);
    canonical.is_dir().then_some(canonical)
}

/// Workspace key Orca Lite uses for `path`: the git worktree root when `path` is
/// inside a repo, otherwise the directory itself.
pub(crate) fn workspace_root_for(path: &str) -> String {
    if let Ok(root_out) = run_git(path, &["rev-parse", "--show-toplevel"]) {
        let root = root_out.trim();
        if !root.is_empty() {
            return crate::store::normalize_path_clean(Path::new(root))
                .to_string_lossy()
                .into_owned();
        }
    }
    crate::store::normalize_path_clean(Path::new(path))
        .to_string_lossy()
        .into_owned()
}

/// Canonical workspace roots of `path`'s git project: the main checkout and every
/// linked worktree. A directory that is not a git repo is a project of its own.
pub(crate) fn project_workspace_paths(path: &str) -> Vec<String> {
    let info = inspect_repo_sync(path);
    if info.is_git_repo {
        let paths: Vec<String> = info.worktrees.into_iter().map(|wt| wt.path).collect();
        if !paths.is_empty() {
            return paths;
        }
    }
    vec![crate::store::normalize_path_clean(Path::new(path))
        .to_string_lossy()
        .into_owned()]
}

pub(crate) fn inspect_repo_sync(path: &str) -> RepoInfo {
    if !Path::new(path).is_dir() {
        return RepoInfo::default();
    }

    let Ok(root_out) = run_git(path, &["rev-parse", "--show-toplevel"]) else {
        return RepoInfo::default();
    };
    let root = crate::store::normalize_path_clean(Path::new(root_out.trim()))
        .to_string_lossy()
        .to_string();

    let wt_output = run_git(&root, &["worktree", "list", "--porcelain"]).unwrap_or_default();
    let mut worktrees = parse_porcelain_worktrees(&wt_output);
    normalize_worktree_paths(&mut worktrees);

    let main_worktree = worktrees.iter().find(|wt| wt.path == root || wt.is_main);
    // `rev-parse --abbrev-ref HEAD` prints the literal "HEAD" while detached.
    // Leave the branch empty so the UI can show `detached @ <hash>` instead.
    let current_branch = if main_worktree.is_some_and(|wt| wt.is_detached) {
        None
    } else {
        main_worktree.and_then(|wt| wt.branch.clone()).or_else(|| {
            run_git(path, &["rev-parse", "--abbrev-ref", "HEAD"])
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && s != "HEAD")
        })
    };

    let worktrees_dir = Some(
        crate::store::normalize_path_clean(&worktrees_base_dir(&root))
            .to_string_lossy()
            .to_string(),
    );

    RepoInfo {
        is_git_repo: true,
        current_branch,
        worktrees_dir,
        worktrees,
    }
}

pub async fn git_inspect_repo(path: String) -> Result<RepoInfo, String> {
    spawn_git_task("inspect", move || Ok(inspect_repo_sync(&path))).await
}

fn parse_branches_output(output: &str) -> Vec<GitBranchInfo> {
    let mut current = Vec::new();
    let mut local = Vec::new();
    let mut remote = Vec::new();

    for line in output.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() {
            continue;
        }
        let mut fields = trimmed.split('\x1f');
        let Some(head_marker) = fields.next() else {
            continue;
        };
        let Some(refname) = fields.next() else {
            continue;
        };
        let symref = fields.next().unwrap_or("").trim();

        if let Some(name) = refname.strip_prefix("refs/heads/") {
            if name.is_empty() {
                continue;
            }
            let is_current = head_marker.trim() == "*";
            let info = GitBranchInfo {
                name: name.to_string(),
                short_name: name.to_string(),
                is_remote: false,
                is_current,
                remote: None,
            };
            if is_current {
                current.push(info);
            } else {
                local.push(info);
            }
        } else if let Some(rest) = refname.strip_prefix("refs/remotes/") {
            if !symref.is_empty() || refname.ends_with("/HEAD") {
                continue;
            }
            let Some((remote_name, short_name)) = rest.split_once('/') else {
                continue;
            };
            if remote_name.is_empty() || short_name.is_empty() {
                continue;
            }
            remote.push(GitBranchInfo {
                name: rest.to_string(),
                short_name: short_name.to_string(),
                is_remote: true,
                is_current: false,
                remote: Some(remote_name.to_string()),
            });
        }
    }

    current.extend(local);
    current.extend(remote);
    current
}

fn list_branches_sync(repo_path: &str) -> Result<Vec<GitBranchInfo>, String> {
    let output = run_git(
        repo_path,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(HEAD)%1f%(refname)%1f%(symref)",
            "refs/heads",
            "refs/remotes",
        ],
    )?;
    Ok(parse_branches_output(&output))
}

fn ensure_has_remotes(repo_path: &str) -> Result<Vec<String>, String> {
    let remotes: Vec<String> = run_git(repo_path, &["remote"])?
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect();
    if remotes.is_empty() {
        return Err("No Git remotes configured for this repository.".to_string());
    }
    Ok(remotes)
}

fn count_fetch_updates(stderr: &str) -> usize {
    stderr
        .lines()
        .filter(|line| {
            line.contains(" -> ")
                || line.contains("[new branch]")
                || line.contains("[new tag]")
                || line.contains("[deleted]")
        })
        .count()
}

fn summarize_fetch_stderr(stderr: &str) -> String {
    match count_fetch_updates(stderr) {
        0 => "Already up to date.".to_string(),
        1 => "Fetched 1 ref update.".to_string(),
        n => format!("Fetched {n} ref updates."),
    }
}

fn is_already_up_to_date(stdout: &str, stderr: &str) -> bool {
    let check = |s: &str| {
        let lower = s.to_ascii_lowercase();
        lower.contains("already up to date") || lower.contains("already up-to-date")
    };
    check(stdout) || check(stderr)
}

fn fetch_repo_sync(repo_path: &str) -> Result<GitSyncResult, String> {
    ensure_has_remotes(repo_path)?;
    let (_, stderr) = run_git_output(repo_path, &["fetch", "--all", "--prune"])?;
    let branches = list_branches_sync(repo_path)?;
    Ok(GitSyncResult {
        message: summarize_fetch_stderr(&stderr),
        branches,
    })
}

fn pull_repo_sync(repo_path: &str, target_branch: Option<&str>) -> Result<GitSyncResult, String> {
    ensure_has_remotes(repo_path)?;

    let target = target_branch.map(str::trim).filter(|s| !s.is_empty());
    let message = match target {
        None => {
            let (stdout, stderr) = run_git_output(repo_path, &["pull", "--ff-only"])?;
            let current = run_git(repo_path, &["rev-parse", "--abbrev-ref", "HEAD"])
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && s != "HEAD");
            if is_already_up_to_date(&stdout, &stderr) {
                match current {
                    Some(branch) => format!("{branch} is already up to date."),
                    None => "Already up to date.".to_string(),
                }
            } else {
                match current {
                    Some(branch) => format!("Pulled latest changes into {branch}."),
                    None => "Pulled latest changes.".to_string(),
                }
            }
        }
        Some(branch) => {
            let local_ref = format!("refs/heads/{branch}");
            let local_exists =
                run_git(repo_path, &["show-ref", "--verify", "--quiet", &local_ref]).is_ok();

            if local_exists {
                let wt_output =
                    run_git(repo_path, &["worktree", "list", "--porcelain"]).unwrap_or_default();
                let mut worktrees = parse_porcelain_worktrees(&wt_output);
                normalize_worktree_paths(&mut worktrees);

                if let Some(wt) = worktrees
                    .iter()
                    .find(|w| w.branch.as_deref() == Some(branch))
                {
                    let (stdout, stderr) = run_git_output(&wt.path, &["pull", "--ff-only"])?;
                    if is_already_up_to_date(&stdout, &stderr) {
                        format!("{branch} is already up to date.")
                    } else {
                        format!("Pulled latest changes into {branch}.")
                    }
                } else {
                    let upstream_out = run_git(
                        repo_path,
                        &[
                            "for-each-ref",
                            "--format=%(upstream:remotename)%1f%(upstream:remoteref)",
                            &local_ref,
                        ],
                    )?;
                    let first_line = upstream_out
                        .lines()
                        .next()
                        .unwrap_or("")
                        .trim_end_matches('\r');
                    let (remote_name, remote_ref) = first_line
                        .split_once('\x1f')
                        .map(|(r, rf)| (r.trim(), rf.trim()))
                        .unwrap_or(("", ""));

                    if remote_name.is_empty() || remote_ref.is_empty() {
                        return Err(format!(
                            "Branch '{branch}' has no upstream tracking branch configured."
                        ));
                    }

                    let local_refspec = format!("{remote_ref}:refs/heads/{branch}");
                    let remote_tracking_refspec = remote_ref
                        .strip_prefix("refs/heads/")
                        .map(|short| format!("+{remote_ref}:refs/remotes/{remote_name}/{short}"));

                    let mut args = vec!["fetch", remote_name, &local_refspec];
                    if let Some(ref tracking) = remote_tracking_refspec {
                        args.push(tracking.as_str());
                    }

                    let (_, stderr) = run_git_output(repo_path, &args)?;
                    if count_fetch_updates(&stderr) == 0 {
                        format!("{branch} is already up to date.")
                    } else {
                        format!("Updated {branch} (fast-forward).")
                    }
                }
            } else {
                let remote_ref = format!("refs/remotes/{branch}");
                let remote_exists =
                    run_git(repo_path, &["show-ref", "--verify", "--quiet", &remote_ref]).is_ok();
                if !remote_exists {
                    return Err(format!("Branch '{branch}' was not found."));
                }
                let Some((remote_name, _)) = branch.split_once('/') else {
                    return Err(format!("Invalid remote branch '{branch}'."));
                };
                let (_, stderr) = run_git_output(repo_path, &["fetch", "--prune", remote_name])?;
                if count_fetch_updates(&stderr) == 0 {
                    format!("{branch} is already up to date.")
                } else {
                    format!("Fetched latest {branch}.")
                }
            }
        }
    };

    let branches = list_branches_sync(repo_path)?;
    Ok(GitSyncResult { message, branches })
}

pub async fn git_list_branches(repo_path: String) -> Result<Vec<GitBranchInfo>, String> {
    spawn_git_task("list branches", move || list_branches_sync(&repo_path)).await
}

pub async fn git_fetch(repo_path: String) -> Result<GitSyncResult, String> {
    spawn_git_task("fetch", move || fetch_repo_sync(&repo_path)).await
}

pub async fn git_pull(
    repo_path: String,
    target_branch: Option<String>,
) -> Result<GitSyncResult, String> {
    spawn_git_task("pull", move || {
        pull_repo_sync(&repo_path, target_branch.as_deref())
    })
    .await
}

pub async fn git_create_worktree(
    repo_path: String,
    branch_name: String,
    base_ref: Option<String>,
) -> Result<CreateWorktreeResult, String> {
    spawn_git_task("create worktree", move || {
        let branch = branch_name.trim();
        if branch.is_empty() {
            return Err("Branch name cannot be empty.".to_string());
        }

        let repo_root_raw = run_git(&repo_path, &["rev-parse", "--show-toplevel"])?;
        let repo_root = crate::store::normalize_path_clean(Path::new(repo_root_raw.trim()))
            .to_string_lossy()
            .to_string();

        let folder_name = sanitize_branch_folder(branch);
        if folder_name.is_empty() {
            return Err("Invalid branch name for folder creation.".to_string());
        }

        let target_path = worktrees_base_dir(&repo_root).join(folder_name);
        if target_path.exists() {
            return Err(format!(
                "Directory '{}' already exists.",
                target_path.display()
            ));
        }

        if let Some(parent) = target_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create worktrees directory: {e}"))?;
        }

        let target_str = crate::store::normalize_path_clean(&target_path)
            .to_string_lossy()
            .to_string();
        let ref_check = format!("refs/heads/{branch}");
        let branch_exists =
            run_git(&repo_root, &["show-ref", "--verify", "--quiet", &ref_check]).is_ok();

        if branch_exists {
            run_git(&repo_root, &["worktree", "add", &target_str, branch])?;
        } else if let Some(base) = base_ref.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let local_base_ref = format!("refs/heads/{base}");
            let base_is_local = run_git(
                &repo_root,
                &["show-ref", "--verify", "--quiet", &local_base_ref],
            )
            .is_ok();
            let remote_base_ref = format!("refs/remotes/{base}");
            let base_is_remote = !base_is_local
                && run_git(
                    &repo_root,
                    &["show-ref", "--verify", "--quiet", &remote_base_ref],
                )
                .is_ok();
            let tracks_same_branch = base_is_remote
                && base
                    .split_once('/')
                    .map(|(_, short)| short == branch)
                    .unwrap_or(false);

            if base_is_remote && !tracks_same_branch {
                run_git(
                    &repo_root,
                    &[
                        "worktree",
                        "add",
                        "--no-track",
                        "-b",
                        branch,
                        &target_str,
                        base,
                    ],
                )?;
            } else if tracks_same_branch {
                run_git(
                    &repo_root,
                    &[
                        "worktree",
                        "add",
                        "--track",
                        "-b",
                        branch,
                        &target_str,
                        base,
                    ],
                )?;
            } else {
                run_git(
                    &repo_root,
                    &["worktree", "add", "-b", branch, &target_str, base],
                )?;
            }
        } else {
            run_git(&repo_root, &["worktree", "add", "-b", branch, &target_str])?;
        }

        let wt_output = run_git(&repo_root, &["worktree", "list", "--porcelain"])?;
        let mut worktrees = parse_porcelain_worktrees(&wt_output);
        normalize_worktree_paths(&mut worktrees);

        let canonical_target = crate::store::normalize_path_clean(&target_path)
            .to_string_lossy()
            .to_string();

        let worktree = worktrees
            .iter()
            .find(|w| w.path == canonical_target || w.path == target_str)
            .cloned()
            .ok_or_else(|| "Worktree created, but not found in git worktree list.".to_string())?;

        Ok(CreateWorktreeResult {
            worktree,
            worktrees,
        })
    })
    .await
}

pub async fn git_remove_worktree(
    repo_path: String,
    worktree_path: String,
    force: bool,
    delete_branch: bool,
    branch_name: Option<String>,
) -> Result<(), String> {
    spawn_git_task("remove worktree", move || {
        let mut args = vec!["worktree", "remove"];
        if force {
            args.push("--force");
        }
        args.push(&worktree_path);

        run_git(&repo_path, &args)?;

        if delete_branch {
            if let Some(branch) = branch_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let flag = if force { "-D" } else { "-d" };
                let _ = run_git(&repo_path, &["branch", flag, branch]);
            }
        }

        Ok(())
    })
    .await
}

fn validate_commit_hash(hash: &str) -> Result<&str, String> {
    let trimmed = hash.trim();
    if trimmed.len() < 4 || trimmed.len() > 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid commit hash.".to_string());
    }
    Ok(trimmed)
}

fn git_status_label(code: char) -> &'static str {
    match code {
        'R' => "renamed",
        'C' => "copied",
        'D' => "deleted",
        'A' => "added",
        'U' => "conflicted",
        _ => "modified",
    }
}

fn parse_status_porcelain_z(output: &str) -> Vec<GitFileChange> {
    let mut files = Vec::new();
    let mut parts = output.split('\0');

    while let Some(entry) = parts.next() {
        if entry.len() < 4 {
            continue;
        }
        let bytes = entry.as_bytes();
        let x = bytes[0] as char;
        let y = bytes[1] as char;
        if bytes[2] != b' ' {
            continue;
        }

        let path = entry[3..].to_string();
        if path.is_empty() {
            continue;
        }

        let is_rename_or_copy = matches!(x, 'R' | 'C') || matches!(y, 'R' | 'C');
        let old_path = if is_rename_or_copy {
            parts
                .next()
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
        } else {
            None
        };

        if x == '!' && y == '!' {
            continue;
        }

        let (status, staged, unstaged) = if x == '?' && y == '?' {
            ("untracked", false, true)
        } else if x == 'U' || y == 'U' || (x == 'A' && y == 'A') || (x == 'D' && y == 'D') {
            ("conflicted", false, true)
        } else {
            let staged = x != ' ';
            let unstaged = y != ' ';
            let primary = [x, y]
                .into_iter()
                .find(|c| matches!(c, 'R' | 'C' | 'D' | 'A'))
                .unwrap_or('M');
            (git_status_label(primary), staged, unstaged)
        };

        files.push(GitFileChange {
            path,
            old_path,
            status: status.to_string(),
            staged,
            unstaged,
        });
    }

    files
}

fn parse_commit_log(output: &str) -> Vec<GitCommitSummary> {
    let mut commits = Vec::new();
    for record in output.split('\x1e') {
        let trimmed = record.trim_matches(|c| c == '\n' || c == '\r');
        if trimmed.is_empty() {
            continue;
        }
        let mut fields = trimmed.split('\x1f');
        let Some(hash) = fields.next().filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(short_hash) = fields.next() else {
            continue;
        };
        let Some(subject) = fields.next() else {
            continue;
        };
        let Some(author) = fields.next() else {
            continue;
        };
        let timestamp = fields
            .next()
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or(0);

        commits.push(GitCommitSummary {
            hash: hash.to_string(),
            short_hash: short_hash.to_string(),
            subject: subject.to_string(),
            author: author.to_string(),
            timestamp,
        });
    }
    commits
}

fn parse_diff_tree_name_status_z(output: &str) -> Vec<GitFileChange> {
    let mut files = Vec::new();
    let mut parts = output.split('\0');

    while let Some(raw_status) = parts.next() {
        let raw_status = raw_status.trim_matches(|c| c == '\n' || c == '\r');
        if raw_status.is_empty() {
            continue;
        }

        let code = raw_status.as_bytes()[0] as char;
        let status = git_status_label(code);
        let Some(first) = parts.next() else { break };

        let (old_path, path) = if matches!(code, 'R' | 'C') {
            let Some(new_path) = parts.next() else { break };
            (Some(first.to_string()), new_path.to_string())
        } else {
            (None, first.to_string())
        };

        if path.is_empty() {
            continue;
        }

        files.push(GitFileChange {
            path,
            old_path,
            status: status.to_string(),
            staged: false,
            unstaged: false,
        });
    }

    files
}

fn parse_commit_detail_output(hash: &str, output: &str) -> GitCommitDetail {
    let (body, files_part) = match output.split_once('\x1e') {
        Some((b, rest)) => (b.trim().to_string(), rest.trim_start_matches('\0')),
        None => (String::new(), output),
    };

    GitCommitDetail {
        hash: hash.to_string(),
        body,
        files: parse_diff_tree_name_status_z(files_part),
    }
}

/// Streams unified diff lines in a single pass with strict byte/line caps.
/// Returns `(result, stopped_early)` so the caller can terminate the child process
/// without buffering multi-MB diffs in RAM.
fn parse_diff_reader<R: BufRead>(
    mut reader: R,
    limits: DiffLimits,
) -> Result<(GitDiffResult, bool), String> {
    let mut out = String::new();
    let mut buf = Vec::with_capacity(256);
    let mut line_count: usize = 0;
    let mut in_hunk = false;
    let mut additions: u32 = 0;
    let mut deletions: u32 = 0;

    loop {
        buf.clear();
        let n = reader
            .read_until(b'\n', &mut buf)
            .map_err(|e| format!("Failed to read git diff: {e}"))?;
        if n == 0 {
            break;
        }
        if buf.ends_with(b"\n") {
            buf.pop();
        }
        if buf.ends_with(b"\r") {
            buf.pop();
        }

        let line = String::from_utf8_lossy(&buf);

        if !in_hunk {
            if (line.starts_with("Binary files ") && line.ends_with(" differ"))
                || line == "GIT binary patch"
            {
                return Ok((
                    GitDiffResult {
                        is_binary: true,
                        ..Default::default()
                    },
                    true,
                ));
            }
            if line.starts_with("@@ ") {
                in_hunk = true;
            }
        } else if line.starts_with("diff --git ") {
            in_hunk = false;
        } else if line.starts_with('+') && !line.starts_with("+++") {
            additions = additions.saturating_add(1);
        } else if line.starts_with('-') && !line.starts_with("---") {
            deletions = deletions.saturating_add(1);
        }

        let needed = line.len() + usize::from(!out.is_empty());
        if line_count >= limits.max_lines || out.len().saturating_add(needed) > limits.max_bytes {
            return Ok((
                GitDiffResult {
                    diff: out,
                    is_binary: false,
                    truncated: true,
                    additions,
                    deletions,
                },
                true,
            ));
        }

        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&line);
        line_count += 1;
    }

    Ok((
        GitDiffResult {
            diff: out,
            is_binary: false,
            truncated: false,
            additions,
            deletions,
        },
        false,
    ))
}

fn run_git_diff_bounded(
    cwd: &str,
    args: &[&str],
    limits: DiffLimits,
) -> Result<GitDiffResult, String> {
    let mut child = git_command(cwd, args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to run git: {e}"))?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Failed to capture git stdout.".to_string())?;
    let mut stderr = child.stderr.take();

    let (result, stopped_early) = parse_diff_reader(BufReader::new(stdout), limits)?;

    if stopped_early {
        let _ = child.kill();
        let _ = child.wait();
        return Ok(result);
    }

    let status = child
        .wait()
        .map_err(|e| format!("Failed to wait for git: {e}"))?;
    if status.success() {
        Ok(result)
    } else {
        let mut err_buf = Vec::new();
        if let Some(ref mut s) = stderr {
            let _ = s.read_to_end(&mut err_buf);
        }
        let msg = String::from_utf8_lossy(&err_buf).trim().to_string();
        Err(if !msg.is_empty() {
            msg
        } else {
            format!("git diff failed with status {status}")
        })
    }
}

fn synthesize_untracked_diff(
    repo_path: &str,
    file_path: &str,
    limits: DiffLimits,
) -> Result<GitDiffResult, String> {
    let rel = Path::new(file_path);
    if rel.is_absolute()
        || rel.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err("Invalid file path.".to_string());
    }

    let full_path = Path::new(repo_path).join(rel);
    let metadata = std::fs::metadata(&full_path)
        .map_err(|e| format!("Could not read file '{file_path}': {e}"))?;

    if metadata.is_dir() {
        return Ok(GitDiffResult::default());
    }

    let mut file = std::fs::File::open(&full_path)
        .map_err(|e| format!("Could not open file '{file_path}': {e}"))?;

    let read_cap = limits.max_bytes + 1;
    let mut buf = Vec::with_capacity((metadata.len() as usize).min(read_cap));
    file.by_ref()
        .take(read_cap as u64)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed to read file '{file_path}': {e}"))?;

    let sniff_len = buf.len().min(BINARY_SNIFF_BYTES);
    if buf[..sniff_len].contains(&0) {
        return Ok(GitDiffResult {
            is_binary: true,
            ..Default::default()
        });
    }

    let mut truncated = buf.len() > limits.max_bytes;
    if truncated {
        buf.truncate(limits.max_bytes);
    }

    let content = String::from_utf8_lossy(&buf);
    let mut shown_count: usize = 0;
    for _ in content.lines() {
        if shown_count >= limits.max_lines {
            truncated = true;
            break;
        }
        shown_count += 1;
    }

    if shown_count == 0 {
        return Ok(GitDiffResult::default());
    }

    let estimated_cap = 96 + file_path.len() * 3 + buf.len() + shown_count * 2;
    let mut diff = String::with_capacity(estimated_cap);
    let _ = write!(
        diff,
        "diff --git a/{file_path} b/{file_path}\nnew file mode 100644\n--- /dev/null\n+++ b/{file_path}\n@@ -0,0 +1,{shown_count} @@"
    );
    for line in content.lines().take(shown_count) {
        diff.push('\n');
        diff.push('+');
        diff.push_str(line);
    }

    Ok(GitDiffResult {
        diff,
        is_binary: false,
        truncated,
        additions: shown_count as u32,
        deletions: 0,
    })
}

/// A worktree's changes in brief. Only the GPUI app reads them so far.
#[allow(dead_code)]
pub mod changes {
    use super::{parse_status_porcelain_z, run_git, spawn_git_task};

    /// What a worktree has changed, for a one-line summary.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct WorktreeChanges {
        /// Changed files, untracked ones included, as the review lists them.
        pub files: usize,
        /// Lines added and removed in tracked files, against HEAD.
        pub additions: u32,
        pub deletions: u32,
        /// Commits ahead of and behind the upstream, when the branch has one.
        pub sync: Option<(u32, u32)>,
    }

    /// Sums `git diff --numstat`; binary files (`-`) count no lines.
    pub(super) fn parse_numstat(output: &str) -> (u32, u32) {
        output.lines().fold((0, 0), |(added, removed), line| {
            let mut fields = line.split('\t');
            let mut count = || {
                fields
                    .next()
                    .and_then(|n| n.parse::<u32>().ok())
                    .unwrap_or(0)
            };
            let (a, r) = (count(), count());
            (added.saturating_add(a), removed.saturating_add(r))
        })
    }

    /// Reads `git rev-list --left-right --count HEAD...@{upstream}`: ahead, then behind.
    pub(super) fn parse_left_right(output: &str) -> Option<(u32, u32)> {
        let mut counts = output.split_whitespace().map(|n| n.parse::<u32>().ok());
        Some((counts.next()??, counts.next()??))
    }

    fn worktree_changes_sync(path: &str) -> Result<WorktreeChanges, String> {
        let status = run_git(path, &["status", "--porcelain=v1", "-uall", "-z"])?;
        // No HEAD yet, or no upstream: those parts stay empty.
        let (additions, deletions) = run_git(path, &["diff", "HEAD", "--numstat"])
            .map(|out| parse_numstat(&out))
            .unwrap_or_default();
        let sync = run_git(
            path,
            &["rev-list", "--left-right", "--count", "HEAD...@{upstream}"],
        )
        .ok()
        .and_then(|out| parse_left_right(&out));
        Ok(WorktreeChanges {
            files: parse_status_porcelain_z(&status).len(),
            additions,
            deletions,
            sync,
        })
    }

    pub async fn git_worktree_changes(path: String) -> Result<WorktreeChanges, String> {
        spawn_git_task("worktree changes", move || worktree_changes_sync(&path)).await
    }
}

pub async fn git_pending_changes(repo_path: String) -> Result<Vec<GitFileChange>, String> {
    spawn_git_task("pending changes", move || {
        let output = run_git(&repo_path, &["status", "--porcelain=v1", "-uall", "-z"])?;
        Ok(parse_status_porcelain_z(&output))
    })
    .await
}

pub async fn git_commit_history(
    repo_path: String,
    limit: Option<u32>,
    skip: Option<u32>,
) -> Result<GitCommitHistoryPage, String> {
    spawn_git_task("commit history", move || {
        let page_size = limit
            .unwrap_or(DEFAULT_COMMIT_LIMIT)
            .clamp(1, MAX_COMMIT_LIMIT) as usize;
        let skip_count = skip.unwrap_or(0);
        let max_count_arg = format!("--max-count={}", page_size + 1);
        let skip_arg = format!("--skip={skip_count}");

        let output = match run_git(
            &repo_path,
            &[
                "log",
                &max_count_arg,
                &skip_arg,
                "--format=%H%x1f%h%x1f%s%x1f%an%x1f%at%x1e",
            ],
        ) {
            Ok(out) => out,
            Err(err)
                if err.contains("does not have any commits yet")
                    || err.contains("bad default revision 'HEAD'") =>
            {
                return Ok(GitCommitHistoryPage {
                    commits: Vec::new(),
                    has_more: false,
                });
            }
            Err(err) => return Err(err),
        };

        let mut commits = parse_commit_log(&output);
        let has_more = commits.len() > page_size;
        if has_more {
            commits.truncate(page_size);
        }

        Ok(GitCommitHistoryPage { commits, has_more })
    })
    .await
}

pub async fn git_commit_files(
    repo_path: String,
    commit_hash: String,
) -> Result<GitCommitDetail, String> {
    spawn_git_task("commit files", move || {
        let hash = validate_commit_hash(&commit_hash)?;
        let output = run_git(
            &repo_path,
            &[
                "diff-tree",
                "--format=%b%x1e",
                "--name-status",
                "-r",
                "-m",
                "--first-parent",
                "--root",
                "-M",
                "-z",
                hash,
            ],
        )?;
        Ok(parse_commit_detail_output(hash, &output))
    })
    .await
}

fn working_diff_sync(
    repo_path: &str,
    file_path: &str,
    status: &str,
    old_path: Option<&str>,
    full_file: bool,
) -> Result<GitDiffResult, String> {
    let (unified_arg, limits) = diff_mode_config(full_file);
    if status == "untracked" {
        return synthesize_untracked_diff(repo_path, file_path, limits);
    }

    let build_args = |target: Option<&'static str>| -> Vec<&str> {
        let mut args = vec!["diff"];
        if let Some(t) = target {
            args.push(t);
        }
        args.extend(["-M", "--no-color", unified_arg, "--"]);
        if let Some(old) = old_path {
            args.push(old);
        }
        args.push(file_path);
        args
    };

    match run_git_diff_bounded(repo_path, &build_args(Some("HEAD")), limits) {
        Ok(result) => Ok(result),
        Err(err)
            if err.contains("ambiguous argument 'HEAD'") || err.contains("unknown revision") =>
        {
            let cached = run_git_diff_bounded(repo_path, &build_args(Some("--cached")), limits)?;
            if cached.diff.is_empty() && !cached.is_binary {
                Ok(run_git_diff_bounded(repo_path, &build_args(None), limits).unwrap_or(cached))
            } else {
                Ok(cached)
            }
        }
        Err(err) => Err(err),
    }
}

fn commit_diff_sync(
    repo_path: &str,
    commit_hash: &str,
    file_path: &str,
    old_path: Option<&str>,
    full_file: bool,
) -> Result<GitDiffResult, String> {
    let hash = validate_commit_hash(commit_hash)?;
    let (unified_arg, limits) = diff_mode_config(full_file);

    let mut args: Vec<&str> = vec![
        "diff-tree",
        "-p",
        "--no-commit-id",
        "-m",
        "--first-parent",
        "--root",
        "-M",
        "--no-color",
        unified_arg,
        hash,
        "--",
    ];
    if let Some(old) = old_path {
        args.push(old);
    }
    args.push(file_path);

    run_git_diff_bounded(repo_path, &args, limits)
}

pub async fn git_working_diff(
    repo_path: String,
    file_path: String,
    status: String,
    old_path: Option<String>,
    full_file: Option<bool>,
) -> Result<GitDiffResult, String> {
    let full = full_file.unwrap_or(false);
    spawn_git_task("working diff", move || {
        working_diff_sync(&repo_path, &file_path, &status, old_path.as_deref(), full)
    })
    .await
}

pub async fn git_commit_diff(
    repo_path: String,
    commit_hash: String,
    file_path: String,
    old_path: Option<String>,
    full_file: Option<bool>,
) -> Result<GitDiffResult, String> {
    let full = full_file.unwrap_or(false);
    spawn_git_task("commit diff", move || {
        commit_diff_sync(
            &repo_path,
            &commit_hash,
            &file_path,
            old_path.as_deref(),
            full,
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    #[test]
    fn numstat_sums_lines_and_skips_binary_files() {
        let out = "12\t3\tsrc/a.rs\n-\t-\tlogo.png\n0\t7\tsrc/b.rs\n";
        assert_eq!(changes::parse_numstat(out), (12, 10));
        assert_eq!(changes::parse_numstat(""), (0, 0));
    }

    #[test]
    fn left_right_reads_ahead_then_behind() {
        assert_eq!(changes::parse_left_right("9\t0\n"), Some((9, 0)));
        assert_eq!(changes::parse_left_right(""), None);
        assert_eq!(changes::parse_left_right("fatal"), None);
    }

    use super::*;
    use std::io::Cursor;

    #[test]
    fn parses_porcelain_worktrees_correctly() {
        let sample = "\
worktree /Users/dev/repo
HEAD 1234567890abcdef
branch refs/heads/main

worktree /Users/dev/repo.worktrees/feat-auth
HEAD fedcba0987654321
branch refs/heads/feat/auth

worktree /Users/dev/repo.worktrees/detached
HEAD aabbccdd11223344
detached
";
        let list = parse_porcelain_worktrees(sample);
        assert_eq!(list.len(), 3);
        assert!(list[0].is_main);
        assert_eq!(list[0].branch.as_deref(), Some("main"));
        assert_eq!(list[0].head, "12345678");

        assert!(!list[1].is_main);
        assert_eq!(list[1].branch.as_deref(), Some("feat/auth"));

        assert!(!list[2].is_main);
        assert!(list[2].is_detached);
        assert_eq!(list[2].branch, None);
    }

    #[test]
    fn detached_head_does_not_report_a_branch_named_head() {
        let dir = std::env::temp_dir().join(format!("orca-lite-detached-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.to_string_lossy().to_string();
        let git = |args: &[&str]| {
            let status = git_command(&path, args).status().unwrap();
            assert!(status.success(), "git {args:?} failed");
        };
        git(&["init", "-b", "main"]);
        git(&[
            "-c",
            "user.email=orca@example.com",
            "-c",
            "user.name=Orca",
            "commit",
            "--allow-empty",
            "-m",
            "init",
        ]);
        git(&["checkout", "--detach", "HEAD"]);

        let info = inspect_repo_sync(&path);
        assert!(info.is_git_repo);
        assert_eq!(info.current_branch, None);
        let main = info.worktrees.iter().find(|wt| wt.is_main).unwrap();
        assert!(main.is_detached);
        assert_eq!(main.head.len(), 8);
        assert!(main.branch.is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn workspace_root_for_maps_a_subdirectory_to_the_worktree() {
        let dir = std::env::temp_dir().join(format!("orca-lite-ws-root-{}", std::process::id()));
        let nested = dir.join("src");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&nested).unwrap();
        let path = dir.to_string_lossy().to_string();
        let git = |args: &[&str]| {
            let status = git_command(&path, args).status().unwrap();
            assert!(status.success(), "git {args:?} failed");
        };
        git(&["init", "-b", "main"]);

        let root = workspace_root_for(&nested.to_string_lossy());
        let expected = crate::store::canonicalize_path_clean(&dir)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(root, expected);

        let plain = std::env::temp_dir().join(format!("orca-lite-ws-plain-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&plain);
        std::fs::create_dir_all(&plain).unwrap();
        let plain_root = workspace_root_for(&plain.to_string_lossy());
        let plain_expected = crate::store::canonicalize_path_clean(&plain)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(plain_root, plain_expected);

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&plain);
    }

    #[test]
    fn sanitizes_branch_folder_names() {
        assert_eq!(sanitize_branch_folder("feat/new-ui"), "feat-new-ui");
        assert_eq!(sanitize_branch_folder("  fix/bug#123  "), "fix-bug-123");
    }

    #[test]
    fn parses_status_porcelain_z_entries() {
        let sample = " M src/App.tsx\0A  src/new.ts\0R  src/renamed.ts\0src/old.ts\0?? untracked file.md\0 D gone.txt\0UU conflict.rs\0";
        let files = parse_status_porcelain_z(sample);
        assert_eq!(files.len(), 6);

        assert_eq!(files[0].path, "src/App.tsx");
        assert_eq!(files[0].status, "modified");
        assert!(!files[0].staged);
        assert!(files[0].unstaged);

        assert_eq!(files[1].path, "src/new.ts");
        assert_eq!(files[1].status, "added");
        assert!(files[1].staged);
        assert!(!files[1].unstaged);

        assert_eq!(files[2].path, "src/renamed.ts");
        assert_eq!(files[2].old_path.as_deref(), Some("src/old.ts"));
        assert_eq!(files[2].status, "renamed");
        assert!(files[2].staged);

        assert_eq!(files[3].path, "untracked file.md");
        assert_eq!(files[3].status, "untracked");
        assert!(!files[3].staged);
        assert!(files[3].unstaged);

        assert_eq!(files[4].path, "gone.txt");
        assert_eq!(files[4].status, "deleted");

        assert_eq!(files[5].path, "conflict.rs");
        assert_eq!(files[5].status, "conflicted");
    }

    #[test]
    fn parses_commit_log_records() {
        let sample = "abcdef1234567890\x1fabcdef12\x1ffeat: add git panel\x1fLevy Nunes\x1f1700000000\x1e\n1234567890abcdef\x1f12345678\x1ffix: edge case | pipe\x1fAlice\x1f1699990000\x1e";
        let commits = parse_commit_log(sample);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].hash, "abcdef1234567890");
        assert_eq!(commits[0].short_hash, "abcdef12");
        assert_eq!(commits[0].subject, "feat: add git panel");
        assert_eq!(commits[0].author, "Levy Nunes");
        assert_eq!(commits[0].timestamp, 1700000000);
        assert_eq!(commits[1].subject, "fix: edge case | pipe");
    }

    #[test]
    fn parses_commit_detail_combined_output() {
        let sample = "Detailed body line\n\x1e\0\nM\0src/main.rs\0R095\0old/name.ts\0new/name.ts\0A\0added.md\0D\0removed.md\0";
        let detail = parse_commit_detail_output("2a7142ad4", sample);
        assert_eq!(detail.hash, "2a7142ad4");
        assert_eq!(detail.body, "Detailed body line");
        assert_eq!(detail.files.len(), 4);
        assert_eq!(detail.files[0].status, "modified");
        assert_eq!(detail.files[0].path, "src/main.rs");
        assert_eq!(detail.files[1].status, "renamed");
        assert_eq!(detail.files[1].old_path.as_deref(), Some("old/name.ts"));
        assert_eq!(detail.files[1].path, "new/name.ts");
        assert_eq!(detail.files[2].status, "added");
        assert_eq!(detail.files[3].status, "deleted");

        let empty_body = parse_commit_detail_output("2a7142ad4", "\x1e\0\nA\0file.rs\0");
        assert!(empty_body.body.is_empty());
        assert_eq!(empty_body.files.len(), 1);
    }

    #[test]
    fn streams_diff_stats_and_detects_binary() {
        let sample = "\
diff --git a/foo.txt b/foo.txt
index 111..222 100644
--- a/foo.txt
+++ b/foo.txt
@@ -1,3 +1,4 @@
 line 1
-old line
+new line
+added line
 line 3";
        let (res, stopped) =
            parse_diff_reader(Cursor::new(sample), COMPACT_DIFF_LIMITS).expect("should parse");
        assert!(!stopped);
        assert!(!res.is_binary);
        assert!(!res.truncated);
        assert_eq!(res.additions, 2);
        assert_eq!(res.deletions, 1);

        let (bin, bin_stopped) = parse_diff_reader(
            Cursor::new("Binary files a/img.png and b/img.png differ\n"),
            COMPACT_DIFF_LIMITS,
        )
        .expect("should parse binary");
        assert!(bin_stopped);
        assert!(bin.is_binary);
        assert!(bin.diff.is_empty());
    }

    #[test]
    fn enforces_diff_limits_and_early_truncation() {
        let mut big = String::from("@@ -1,10 +1,10 @@\n");
        for i in 1..=10 {
            let _ = writeln!(big, " line {i:02}");
        }

        let tight_lines = DiffLimits {
            max_bytes: 1024,
            max_lines: 5,
        };
        let (res_lines, stopped_lines) =
            parse_diff_reader(Cursor::new(&big), tight_lines).expect("parse tight lines");
        assert!(stopped_lines);
        assert!(res_lines.truncated);
        assert_eq!(res_lines.diff.lines().count(), 5);

        let tight_bytes = DiffLimits {
            max_bytes: 32,
            max_lines: 100,
        };
        let (res_bytes, stopped_bytes) =
            parse_diff_reader(Cursor::new(&big), tight_bytes).expect("parse tight bytes");
        assert!(stopped_bytes);
        assert!(res_bytes.truncated);
        assert!(res_bytes.diff.len() <= 32);

        let (res_full, stopped_full) =
            parse_diff_reader(Cursor::new(&big), FULL_FILE_DIFF_LIMITS).expect("parse full");
        assert!(!stopped_full);
        assert!(!res_full.truncated);
        assert_eq!(res_full.diff.lines().count(), 11);

        assert_eq!(
            diff_mode_config(false),
            (COMPACT_UNIFIED_CONTEXT, COMPACT_DIFF_LIMITS)
        );
        assert_eq!(
            diff_mode_config(true),
            (FULL_FILE_UNIFIED_CONTEXT, FULL_FILE_DIFF_LIMITS)
        );
    }

    #[test]
    fn streams_compact_and_full_file_working_and_commit_diffs() {
        let unique = format!(
            "orca-lite-fulldiff-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let root = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&root).expect("create temp repo dir");
        let repo_str = root.to_string_lossy().to_string();

        run_git(&repo_str, &["init", "-b", "main"]).expect("init");
        run_git(&repo_str, &["config", "user.email", "test@example.com"]).expect("email");
        run_git(&repo_str, &["config", "user.name", "Test"]).expect("name");

        let file_path = root.join("sample.txt");
        let base_content: String = (1..=30).map(|i| format!("line {i}\n")).collect();
        std::fs::write(&file_path, &base_content).expect("write base");
        run_git(&repo_str, &["add", "sample.txt"]).expect("add base");
        run_git(&repo_str, &["commit", "-m", "initial"]).expect("commit 1");

        // Modify line 15 and commit (tests commit diff)
        let commit_content: String = (1..=30)
            .map(|i| {
                if i == 15 {
                    "line 15 committed\n".to_string()
                } else {
                    format!("line {i}\n")
                }
            })
            .collect();
        std::fs::write(&file_path, &commit_content).expect("write commit");
        run_git(&repo_str, &["add", "sample.txt"]).expect("add commit");
        run_git(&repo_str, &["commit", "-m", "update line 15"]).expect("commit 2");
        let head_hash = run_git(&repo_str, &["rev-parse", "HEAD"])
            .expect("rev-parse")
            .trim()
            .to_string();

        let commit_compact = commit_diff_sync(&repo_str, &head_hash, "sample.txt", None, false)
            .expect("commit compact");
        let commit_full =
            commit_diff_sync(&repo_str, &head_hash, "sample.txt", None, true).expect("commit full");

        assert!(!commit_compact.diff.contains(" line 1\n"));
        assert!(!commit_compact.diff.contains(" line 30"));
        assert!(commit_full.diff.contains(" line 1\n"));
        assert!(commit_full.diff.contains(" line 30"));
        assert_eq!(commit_compact.additions, 1);
        assert_eq!(commit_compact.deletions, 1);
        assert_eq!(commit_full.additions, 1);
        assert_eq!(commit_full.deletions, 1);

        // Modify line 25 in working tree (tests working diff)
        let working_content: String = (1..=30)
            .map(|i| {
                if i == 15 {
                    "line 15 committed\n".to_string()
                } else if i == 25 {
                    "line 25 working\n".to_string()
                } else {
                    format!("line {i}\n")
                }
            })
            .collect();
        std::fs::write(&file_path, &working_content).expect("write working");

        let work_compact = working_diff_sync(&repo_str, "sample.txt", "modified", None, false)
            .expect("working compact");
        let work_full = working_diff_sync(&repo_str, "sample.txt", "modified", None, true)
            .expect("working full");

        assert!(!work_compact.diff.contains(" line 1\n"));
        assert!(work_full.diff.contains(" line 1\n"));
        assert!(work_full.diff.contains(" line 30"));
        assert_eq!(work_compact.additions, 1);
        assert_eq!(work_full.additions, 1);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn validates_commit_hashes() {
        assert!(validate_commit_hash("2a7142ad4").is_ok());
        assert!(validate_commit_hash("--exec=evil").is_err());
        assert!(validate_commit_hash("abc").is_err());
    }

    #[test]
    fn compares_repo_info_for_equality() {
        let wt_a = WorktreeInfo {
            path: "/repo".to_string(),
            head: "12345678".to_string(),
            branch: Some("main".to_string()),
            is_main: true,
            is_detached: false,
        };
        let repo_a = RepoInfo {
            is_git_repo: true,
            current_branch: Some("main".to_string()),
            worktrees_dir: Some("/repo.worktrees".to_string()),
            worktrees: vec![wt_a.clone()],
        };
        let repo_b = repo_a.clone();
        let mut repo_c = repo_a.clone();
        repo_c.worktrees[0].branch = Some("feat/new".to_string());

        assert_eq!(repo_a, repo_b);
        assert_ne!(repo_a, repo_c);
    }

    #[test]
    fn resolves_common_git_dir_for_main_and_linked_worktree() {
        let unique = format!(
            "orca-lite-git-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let root = std::env::temp_dir().join(unique);
        let repo_dir = root.join("repo");
        let non_git_dir = root.join("plain");
        let linked_wt_dir = root.join("linked-wt");

        std::fs::create_dir_all(&repo_dir).expect("create repo dir");
        std::fs::create_dir_all(&non_git_dir).expect("create non-git dir");

        let repo_str = repo_dir.to_string_lossy().to_string();
        let non_git_str = non_git_dir.to_string_lossy().to_string();
        let linked_str = linked_wt_dir.to_string_lossy().to_string();

        let _ = run_git(&repo_str, &["init", "-b", "main"]).expect("git init");
        let _ = run_git(&repo_str, &["config", "user.email", "test@example.com"]);
        let _ = run_git(&repo_str, &["config", "user.name", "Test"]);
        let _ = run_git(&repo_str, &["commit", "--allow-empty", "-m", "init"]).expect("commit");
        let _ = run_git(&repo_str, &["worktree", "add", "-b", "feat", &linked_str])
            .expect("worktree add");

        let main_common = resolve_git_common_dir(&repo_str);
        let linked_common = resolve_git_common_dir(&linked_str);
        let plain_common = resolve_git_common_dir(&non_git_str);

        let expected =
            crate::store::canonicalize_path_clean(&repo_dir.join(".git")).expect("canonical .git");
        assert_eq!(main_common.as_ref(), Some(&expected));
        assert_eq!(linked_common.as_ref(), Some(&expected));
        assert_eq!(plain_common, None);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn parses_local_and_remote_branches_with_current_first() {
        let sample = "\
 \x1frefs/heads/feat/ui\x1f
*\x1frefs/heads/main\x1f
 \x1frefs/remotes/origin/HEAD\x1frefs/remotes/origin/main
 \x1frefs/remotes/origin/main\x1f
 \x1frefs/remotes/origin/feat/remote-only\x1f
 \x1frefs/remotes/upstream/release/v2\x1f
";
        let branches = parse_branches_output(sample);
        assert_eq!(branches.len(), 5);

        assert_eq!(branches[0].name, "main");
        assert!(branches[0].is_current);
        assert!(!branches[0].is_remote);

        assert_eq!(branches[1].name, "feat/ui");
        assert!(!branches[1].is_current);
        assert!(!branches[1].is_remote);

        assert_eq!(branches[2].name, "origin/main");
        assert_eq!(branches[2].short_name, "main");
        assert_eq!(branches[2].remote.as_deref(), Some("origin"));
        assert!(branches[2].is_remote);

        assert_eq!(branches[3].name, "origin/feat/remote-only");
        assert_eq!(branches[3].short_name, "feat/remote-only");

        assert_eq!(branches[4].name, "upstream/release/v2");
        assert_eq!(branches[4].remote.as_deref(), Some("upstream"));
        assert_eq!(branches[4].short_name, "release/v2");
    }

    #[test]
    fn summarizes_fetch_stderr_counts() {
        assert_eq!(summarize_fetch_stderr(""), "Already up to date.");
        assert_eq!(
            summarize_fetch_stderr("From origin\n * [new branch] feat/x -> origin/feat/x\n"),
            "Fetched 1 ref update."
        );
        assert_eq!(
            summarize_fetch_stderr(
                "From origin\n   111..222 main -> origin/main\n - [deleted] (none) -> origin/old\n"
            ),
            "Fetched 2 ref updates."
        );
    }

    #[test]
    fn fetches_and_pulls_current_and_non_checked_out_branches() {
        let unique = format!(
            "orca-lite-sync-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let root = std::env::temp_dir().join(unique);
        let bare_dir = root.join("remote.git");
        let repo_a = root.join("repo-a");
        let repo_b = root.join("repo-b");

        std::fs::create_dir_all(&bare_dir).expect("create bare dir");
        std::fs::create_dir_all(&repo_a).expect("create repo-a dir");

        let bare_str = bare_dir.to_string_lossy().to_string();
        let a_str = repo_a.to_string_lossy().to_string();
        let b_str = repo_b.to_string_lossy().to_string();

        // Repo without remotes should fail cleanly
        run_git(&a_str, &["init", "-b", "main"]).expect("init a");
        run_git(&a_str, &["config", "user.email", "test@example.com"]).expect("email a");
        run_git(&a_str, &["config", "user.name", "Test"]).expect("name a");
        run_git(&a_str, &["commit", "--allow-empty", "-m", "initial"]).expect("commit 1");
        assert!(fetch_repo_sync(&a_str).is_err());

        // Set up bare remote and push main
        run_git(&bare_str, &["init", "--bare", "-b", "main"]).expect("init bare");
        run_git(&a_str, &["remote", "add", "origin", &bare_str]).expect("add remote");
        run_git(&a_str, &["push", "-u", "origin", "main"]).expect("push main");

        // Clone into repo-b, push a new commit on main and a new branch feat/remote-new
        run_git(&root.to_string_lossy(), &["clone", &bare_str, &b_str]).expect("clone b");
        run_git(&b_str, &["config", "user.email", "test@example.com"]).expect("email b");
        run_git(&b_str, &["config", "user.name", "Test"]).expect("name b");
        run_git(&b_str, &["commit", "--allow-empty", "-m", "second on main"]).expect("commit 2");
        run_git(&b_str, &["push", "origin", "main"]).expect("push main 2");
        run_git(&b_str, &["checkout", "-b", "feat/remote-new"]).expect("checkout feat");
        run_git(&b_str, &["commit", "--allow-empty", "-m", "feat commit"]).expect("commit feat");
        run_git(&b_str, &["push", "origin", "feat/remote-new"]).expect("push feat");

        // 1. Fetch in repo-a discovers origin/feat/remote-new
        let fetched = fetch_repo_sync(&a_str).expect("fetch in repo-a");
        assert!(fetched
            .branches
            .iter()
            .any(|b| b.is_remote && b.name == "origin/feat/remote-new"));
        assert!(fetched.message.starts_with("Fetched"));

        // 2. Pull current branch (main) in repo-a fast-forwards main
        let pulled_main = pull_repo_sync(&a_str, None).expect("pull main");
        assert!(pulled_main
            .message
            .contains("Pulled latest changes into main"));
        let pulled_again = pull_repo_sync(&a_str, Some("main")).expect("pull main again");
        assert_eq!(pulled_again.message, "main is already up to date.");

        // 3. Switch repo-a off main, push another commit to main from repo-b, and pull non-checked-out main
        run_git(&a_str, &["checkout", "-b", "local-work"]).expect("checkout local-work");
        run_git(&b_str, &["checkout", "main"]).expect("b checkout main");
        run_git(&b_str, &["commit", "--allow-empty", "-m", "third on main"]).expect("commit 3");
        run_git(&b_str, &["push", "origin", "main"]).expect("push main 3");

        let pulled_bg = pull_repo_sync(&a_str, Some("main")).expect("pull non-checked-out main");
        assert_eq!(pulled_bg.message, "Updated main (fast-forward).");

        let main_a_head = run_git(&a_str, &["rev-parse", "refs/heads/main"]).expect("rev-parse a");
        let main_b_head = run_git(&b_str, &["rev-parse", "refs/heads/main"]).expect("rev-parse b");
        assert_eq!(main_a_head.trim(), main_b_head.trim());

        let _ = std::fs::remove_dir_all(&root);
    }
}

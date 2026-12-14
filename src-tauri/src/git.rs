use serde::Serialize;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

const MAX_DIFF_BYTES: usize = 256 * 1024;
const MAX_DIFF_LINES: usize = 4000;
const BINARY_SNIFF_BYTES: usize = 8192;
const DEFAULT_COMMIT_LIMIT: u32 = 50;
const MAX_COMMIT_LIMIT: u32 = 200;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInfo {
    pub path: String,
    pub head: String,
    pub branch: Option<String>,
    pub is_main: bool,
    pub is_detached: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoInfo {
    pub is_git_repo: bool,
    pub current_branch: Option<String>,
    pub worktrees_dir: Option<String>,
    pub worktrees: Vec<WorktreeInfo>,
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDiffResult {
    pub diff: String,
    pub is_binary: bool,
    pub truncated: bool,
    pub additions: u32,
    pub deletions: u32,
}

fn run_git(cwd: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .current_dir(cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(args)
        .output()
        .map_err(|e| format!("Erro ao executar git: {e}"))?;

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Err(if !stderr.is_empty() { stderr } else { stdout })
    }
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
        let trimmed = line.trim();
        if trimmed.is_empty() {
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

fn inspect_repo_sync(path: &str) -> RepoInfo {
    if !Path::new(path).is_dir() {
        return RepoInfo::default();
    }

    let Ok(root_out) = run_git(path, &["rev-parse", "--show-toplevel"]) else {
        return RepoInfo::default();
    };
    let root = root_out.trim().to_string();

    let wt_output = run_git(&root, &["worktree", "list", "--porcelain"]).unwrap_or_default();
    let worktrees = parse_porcelain_worktrees(&wt_output);

    let current_branch = worktrees
        .iter()
        .find(|wt| wt.path == root || wt.is_main)
        .and_then(|wt| wt.branch.clone())
        .or_else(|| {
            run_git(path, &["rev-parse", "--abbrev-ref", "HEAD"])
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        });

    let worktrees_dir = Some(worktrees_base_dir(&root).to_string_lossy().to_string());

    RepoInfo {
        is_git_repo: true,
        current_branch,
        worktrees_dir,
        worktrees,
    }
}

#[tauri::command]
pub async fn git_inspect_repo(path: String) -> Result<RepoInfo, String> {
    tauri::async_runtime::spawn_blocking(move || inspect_repo_sync(&path))
        .await
        .map_err(|e| format!("Git inspect task failed: {e}"))
}

#[tauri::command]
pub async fn git_list_branches(repo_path: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let output = run_git(
            &repo_path,
            &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
        )?;
        Ok(output
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect())
    })
    .await
    .map_err(|e| format!("Git list branches task failed: {e}"))?
}

#[tauri::command]
pub async fn git_create_worktree(
    repo_path: String,
    branch_name: String,
    base_ref: Option<String>,
) -> Result<CreateWorktreeResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let branch = branch_name.trim();
        if branch.is_empty() {
            return Err("Nome da branch não pode estar vazio.".to_string());
        }

        let repo_root = run_git(&repo_path, &["rev-parse", "--show-toplevel"])?
            .trim()
            .to_string();

        let folder_name = sanitize_branch_folder(branch);
        if folder_name.is_empty() {
            return Err("Nome de branch inválido para criar pasta.".to_string());
        }

        let target_path = worktrees_base_dir(&repo_root).join(folder_name);
        if target_path.exists() {
            return Err(format!("O diretório '{}' já existe.", target_path.display()));
        }

        if let Some(parent) = target_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Não foi possível criar pasta de worktrees: {e}"))?;
        }

        let target_str = target_path.to_string_lossy().to_string();
        let ref_check = format!("refs/heads/{branch}");
        let branch_exists =
            run_git(&repo_root, &["show-ref", "--verify", "--quiet", &ref_check]).is_ok();

        if branch_exists {
            run_git(&repo_root, &["worktree", "add", &target_str, branch])?;
        } else if let Some(base) = base_ref.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            run_git(&repo_root, &["worktree", "add", "-b", branch, &target_str, base])?;
        } else {
            run_git(&repo_root, &["worktree", "add", "-b", branch, &target_str])?;
        }

        let wt_output = run_git(&repo_root, &["worktree", "list", "--porcelain"])?;
        let worktrees = parse_porcelain_worktrees(&wt_output);

        let canonical_target = std::fs::canonicalize(&target_path)
            .unwrap_or(target_path)
            .to_string_lossy()
            .to_string();

        let worktree = worktrees
            .iter()
            .find(|w| w.path == canonical_target || w.path == target_str)
            .cloned()
            .ok_or_else(|| "Worktree criada, mas não encontrada na listagem do git.".to_string())?;

        Ok(CreateWorktreeResult {
            worktree,
            worktrees,
        })
    })
    .await
    .map_err(|e| format!("Git create worktree task failed: {e}"))?
}

#[tauri::command]
pub async fn git_remove_worktree(
    repo_path: String,
    worktree_path: String,
    force: bool,
    delete_branch: bool,
    branch_name: Option<String>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut args = vec!["worktree", "remove"];
        if force {
            args.push("--force");
        }
        args.push(&worktree_path);

        run_git(&repo_path, &args)?;

        if delete_branch {
            if let Some(branch) = branch_name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                let flag = if force { "-D" } else { "-d" };
                let _ = run_git(&repo_path, &["branch", flag, branch]);
            }
        }

        Ok(())
    })
    .await
    .map_err(|e| format!("Git remove worktree task failed: {e}"))?
}

fn validate_commit_hash(hash: &str) -> Result<&str, String> {
    let trimmed = hash.trim();
    if trimmed.len() < 4
        || trimmed.len() > 64
        || !trimmed.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("Hash de commit inválido.".to_string());
    }
    Ok(trimmed)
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

        let is_rename_or_copy = x == 'R' || x == 'C' || y == 'R' || y == 'C';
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
            let status = if x == 'R' || y == 'R' {
                "renamed"
            } else if x == 'C' || y == 'C' {
                "copied"
            } else if x == 'D' || y == 'D' {
                "deleted"
            } else if x == 'A' || y == 'A' {
                "added"
            } else {
                "modified"
            };
            (status, staged, unstaged)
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
        let (status, old_path, path) = match code {
            'R' | 'C' => {
                let Some(old) = parts.next() else { break };
                let Some(new) = parts.next() else { break };
                let label = if code == 'R' { "renamed" } else { "copied" };
                (label, Some(old.to_string()), new.to_string())
            }
            'A' => {
                let Some(p) = parts.next() else { break };
                ("added", None, p.to_string())
            }
            'D' => {
                let Some(p) = parts.next() else { break };
                ("deleted", None, p.to_string())
            }
            'U' => {
                let Some(p) = parts.next() else { break };
                ("conflicted", None, p.to_string())
            }
            _ => {
                let Some(p) = parts.next() else { break };
                ("modified", None, p.to_string())
            }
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

fn build_diff_result(raw: &str) -> GitDiffResult {
    let is_binary = raw
        .lines()
        .any(|line| (line.starts_with("Binary files ") && line.ends_with(" differ")) || line == "GIT binary patch");

    if is_binary {
        return GitDiffResult {
            diff: String::new(),
            is_binary: true,
            truncated: false,
            additions: 0,
            deletions: 0,
        };
    }

    let mut out = String::with_capacity(raw.len().min(MAX_DIFF_BYTES));
    let mut line_count: usize = 0;
    let mut truncated = false;
    let mut in_hunk = false;
    let mut additions: u32 = 0;
    let mut deletions: u32 = 0;

    for line in raw.lines() {
        if line.starts_with("@@ ") {
            in_hunk = true;
        } else if line.starts_with("diff --git ") {
            in_hunk = false;
        } else if in_hunk {
            if line.starts_with('+') && !line.starts_with("+++") {
                additions = additions.saturating_add(1);
            } else if line.starts_with('-') && !line.starts_with("---") {
                deletions = deletions.saturating_add(1);
            }
        }

        if truncated {
            continue;
        }

        let needed = line.len() + usize::from(!out.is_empty());
        if line_count >= MAX_DIFF_LINES || out.len().saturating_add(needed) > MAX_DIFF_BYTES {
            truncated = true;
            continue;
        }

        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
        line_count += 1;
    }

    GitDiffResult {
        diff: out,
        is_binary: false,
        truncated,
        additions,
        deletions,
    }
}

fn synthesize_untracked_diff(repo_path: &str, file_path: &str) -> Result<GitDiffResult, String> {
    let rel = Path::new(file_path);
    if rel.is_absolute()
        || rel
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
    {
        return Err("Caminho de arquivo inválido.".to_string());
    }

    let full_path = Path::new(repo_path).join(rel);
    let metadata = std::fs::metadata(&full_path)
        .map_err(|e| format!("Não foi possível ler o arquivo '{file_path}': {e}"))?;

    if metadata.is_dir() {
        return Ok(GitDiffResult {
            diff: String::new(),
            is_binary: false,
            truncated: false,
            additions: 0,
            deletions: 0,
        });
    }

    let mut file = std::fs::File::open(&full_path)
        .map_err(|e| format!("Não foi possível abrir o arquivo '{file_path}': {e}"))?;

    let read_cap = MAX_DIFF_BYTES + 1;
    let mut buf = Vec::with_capacity((metadata.len() as usize).min(read_cap));
    file.by_ref()
        .take(read_cap as u64)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Erro ao ler arquivo '{file_path}': {e}"))?;

    let sniff_len = buf.len().min(BINARY_SNIFF_BYTES);
    if buf[..sniff_len].contains(&0) {
        return Ok(GitDiffResult {
            diff: String::new(),
            is_binary: true,
            truncated: false,
            additions: 0,
            deletions: 0,
        });
    }

    let mut truncated = buf.len() > MAX_DIFF_BYTES;
    if truncated {
        buf.truncate(MAX_DIFF_BYTES);
    }

    let content = String::from_utf8_lossy(&buf);
    let all_lines: Vec<&str> = content.lines().collect();
    if all_lines.is_empty() {
        return Ok(GitDiffResult {
            diff: String::new(),
            is_binary: false,
            truncated: false,
            additions: 0,
            deletions: 0,
        });
    }

    let shown_count = all_lines.len().min(MAX_DIFF_LINES);
    if all_lines.len() > MAX_DIFF_LINES {
        truncated = true;
    }

    let mut diff = format!(
        "diff --git a/{file_path} b/{file_path}\nnew file mode 100644\n--- /dev/null\n+++ b/{file_path}\n@@ -0,0 +1,{shown_count} @@"
    );
    for line in &all_lines[..shown_count] {
        diff.push('\n');
        diff.push('+');
        diff.push_str(line);
    }

    Ok(GitDiffResult {
        diff,
        is_binary: false,
        truncated,
        additions: all_lines.len() as u32,
        deletions: 0,
    })
}

#[tauri::command]
pub async fn git_pending_changes(repo_path: String) -> Result<Vec<GitFileChange>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let output = run_git(&repo_path, &["status", "--porcelain=v1", "-uall", "-z"])?;
        Ok(parse_status_porcelain_z(&output))
    })
    .await
    .map_err(|e| format!("Git pending changes task failed: {e}"))?
}

#[tauri::command]
pub async fn git_commit_history(
    repo_path: String,
    limit: Option<u32>,
    skip: Option<u32>,
) -> Result<GitCommitHistoryPage, String> {
    tauri::async_runtime::spawn_blocking(move || {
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
    .map_err(|e| format!("Git commit history task failed: {e}"))?
}

#[tauri::command]
pub async fn git_commit_files(
    repo_path: String,
    commit_hash: String,
) -> Result<GitCommitDetail, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let hash = validate_commit_hash(&commit_hash)?;

        let body = run_git(&repo_path, &["show", "-s", "--format=%b", hash])
            .unwrap_or_default()
            .trim()
            .to_string();

        let files_output = run_git(
            &repo_path,
            &[
                "diff-tree",
                "--no-commit-id",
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

        Ok(GitCommitDetail {
            hash: hash.to_string(),
            body,
            files: parse_diff_tree_name_status_z(&files_output),
        })
    })
    .await
    .map_err(|e| format!("Git commit files task failed: {e}"))?
}

#[tauri::command]
pub async fn git_working_diff(
    repo_path: String,
    file_path: String,
    status: String,
    old_path: Option<String>,
) -> Result<GitDiffResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if status == "untracked" {
            return synthesize_untracked_diff(&repo_path, &file_path);
        }

        let has_head = run_git(&repo_path, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_ok();
        let mut args: Vec<&str> = Vec::with_capacity(9);

        if has_head {
            args.extend(["diff", "HEAD", "-M", "--no-color", "--unified=3", "--"]);
        } else {
            args.extend(["diff", "--cached", "-M", "--no-color", "--unified=3", "--"]);
        }

        if let Some(ref old) = old_path {
            args.push(old.as_str());
        }
        args.push(file_path.as_str());

        let mut raw = run_git(&repo_path, &args)?;
        if raw.is_empty() && !has_head {
            let fallback_args = ["diff", "--no-color", "--unified=3", "--", file_path.as_str()];
            raw = run_git(&repo_path, &fallback_args).unwrap_or_default();
        }

        Ok(build_diff_result(&raw))
    })
    .await
    .map_err(|e| format!("Git working diff task failed: {e}"))?
}

#[tauri::command]
pub async fn git_commit_diff(
    repo_path: String,
    commit_hash: String,
    file_path: String,
    old_path: Option<String>,
) -> Result<GitDiffResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let hash = validate_commit_hash(&commit_hash)?;

        let mut args: Vec<&str> = vec![
            "diff-tree",
            "-p",
            "--no-commit-id",
            "-m",
            "--first-parent",
            "--root",
            "-M",
            "--no-color",
            "--unified=3",
            hash,
            "--",
        ];
        if let Some(ref old) = old_path {
            args.push(old.as_str());
        }
        args.push(file_path.as_str());

        let raw = run_git(&repo_path, &args)?;
        Ok(build_diff_result(&raw))
    })
    .await
    .map_err(|e| format!("Git commit diff task failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn parses_diff_tree_name_status_z() {
        let sample = "M\0src/main.rs\0R095\0old/name.ts\0new/name.ts\0A\0added.md\0D\0removed.md\0";
        let files = parse_diff_tree_name_status_z(sample);
        assert_eq!(files.len(), 4);
        assert_eq!(files[0].status, "modified");
        assert_eq!(files[0].path, "src/main.rs");
        assert_eq!(files[1].status, "renamed");
        assert_eq!(files[1].old_path.as_deref(), Some("old/name.ts"));
        assert_eq!(files[1].path, "new/name.ts");
        assert_eq!(files[2].status, "added");
        assert_eq!(files[3].status, "deleted");
    }

    #[test]
    fn builds_diff_stats_and_detects_binary() {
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
        let res = build_diff_result(sample);
        assert!(!res.is_binary);
        assert!(!res.truncated);
        assert_eq!(res.additions, 2);
        assert_eq!(res.deletions, 1);

        let bin = build_diff_result("Binary files a/img.png and b/img.png differ\n");
        assert!(bin.is_binary);
        assert!(bin.diff.is_empty());
    }

    #[test]
    fn validates_commit_hashes() {
        assert!(validate_commit_hash("2a7142ad4").is_ok());
        assert!(validate_commit_hash("--exec=evil").is_err());
        assert!(validate_commit_hash("abc").is_err());
    }
}

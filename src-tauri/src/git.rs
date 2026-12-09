use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;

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
}

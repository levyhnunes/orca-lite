use crate::git::{inspect_repo_sync, resolve_git_common_dir, RepoInfo};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use tokio::sync::mpsc;
use tokio::time::Instant;

pub const GIT_REPO_UPDATED_EVENT: &str = "git-repo-updated";
const DEBOUNCE_WINDOW: Duration = Duration::from_millis(200);

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WatchedProjectInput {
    pub project_id: String,
    pub path: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GitRepoUpdatedPayload {
    pub project_id: String,
    pub repo_info: RepoInfo,
}

#[derive(Clone, Debug, Default)]
struct WatchedCommonDir {
    watching_worktrees: bool,
    projects: Vec<WatchedProjectInput>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct WatchDiff {
    to_unwatch: Vec<PathBuf>,
    to_watch: Vec<PathBuf>,
}

enum CoordinatorMsg {
    FsEvent(Vec<PathBuf>),
    SyncResolved {
        generation: u64,
        desired: HashMap<PathBuf, Vec<WatchedProjectInput>>,
        active_project_ids: HashSet<String>,
    },
    AttachAndEmit {
        project: WatchedProjectInput,
        common_git_dir: PathBuf,
        repo_info: RepoInfo,
    },
    InspectionDone {
        common_git_dir: PathBuf,
        results: Vec<(String, RepoInfo)>,
    },
    Shutdown,
}

pub struct GitWatcher {
    tx: mpsc::UnboundedSender<CoordinatorMsg>,
    sync_generation: AtomicU64,
}

impl GitWatcher {
    pub fn start(app_handle: &AppHandle) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let event_tx = tx.clone();

        let watcher = match notify::recommended_watcher(move |res: notify::Result<Event>| {
            let Ok(event) = res else {
                return;
            };
            if matches!(event.kind, EventKind::Access(_)) || event.paths.is_empty() {
                return;
            }
            let _ = event_tx.send(CoordinatorMsg::FsEvent(event.paths));
        }) {
            Ok(w) => Some(w),
            Err(err) => {
                eprintln!("Git metadata watcher disabled: {err}");
                None
            }
        };

        let app = app_handle.clone();
        let coordinator_tx = tx.clone();
        tauri::async_runtime::spawn(run_coordinator(app, watcher, coordinator_tx, rx));

        Self {
            tx,
            sync_generation: AtomicU64::new(0),
        }
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(CoordinatorMsg::Shutdown);
    }
}

/// Returns `true` only when `event_path` points to Git metadata that can affect
/// the checked-out branch/HEAD or the list of worktrees:
/// - `<common_git_dir>/HEAD`
/// - `<common_git_dir>/worktrees`
/// - `<common_git_dir>/worktrees/<name>`
/// - `<common_git_dir>/worktrees/<name>/HEAD`
/// - `<common_git_dir>/worktrees/<name>/gitdir`
/// - `<common_git_dir>` itself ONLY if it no longer exists (`.git` deleted)
///
/// Explicitly ignores lockfiles (`*.lock`), `index`, `objects/`, `refs/`, `logs/`,
/// and any other non-worktree/HEAD metadata to avoid spurious inspections.
pub(crate) fn is_relevant_git_metadata_path(common_git_dir: &Path, event_path: &Path) -> bool {
    #[cfg(windows)]
    let normalized_event = PathBuf::from(crate::store::normalize_windows_path_string(
        &event_path.to_string_lossy(),
    ));
    #[cfg(windows)]
    let event_path = normalized_event.as_path();

    let Ok(rel) = event_path.strip_prefix(common_git_dir) else {
        return false;
    };

    if rel.as_os_str().is_empty() {
        return !common_git_dir.exists();
    }

    if let Some(name) = event_path.file_name().and_then(|n| n.to_str()) {
        if name.ends_with(".lock") {
            return false;
        }
    }

    let mut components = rel.components().filter_map(|c| match c {
        Component::Normal(os) => os.to_str(),
        _ => None,
    });

    match (components.next(), components.next(), components.next(), components.next()) {
        (Some("HEAD"), None, _, _) => true,
        (Some("worktrees"), None, _, _) => true,
        (Some("worktrees"), Some(_wt_name), None, _) => true,
        (Some("worktrees"), Some(_wt_name), Some("HEAD" | "gitdir"), None) => true,
        _ => false,
    }
}

fn compute_watch_diff(
    current: &HashMap<PathBuf, WatchedCommonDir>,
    desired: &HashMap<PathBuf, Vec<WatchedProjectInput>>,
) -> WatchDiff {
    let mut to_unwatch: Vec<PathBuf> = current
        .keys()
        .filter(|dir| !desired.contains_key(*dir))
        .cloned()
        .collect();
    to_unwatch.sort();

    let mut to_watch: Vec<PathBuf> = desired
        .keys()
        .filter(|dir| !current.contains_key(*dir))
        .cloned()
        .collect();
    to_watch.sort();

    WatchDiff {
        to_unwatch,
        to_watch,
    }
}

fn update_cache_and_should_emit(
    cache: &mut HashMap<String, RepoInfo>,
    project_id: &str,
    next: &RepoInfo,
) -> bool {
    if cache.get(project_id) == Some(next) {
        return false;
    }
    cache.insert(project_id.to_string(), next.clone());
    true
}

fn watch_common_dir(watcher: &mut Option<RecommendedWatcher>, common_git_dir: &Path) -> bool {
    let Some(w) = watcher.as_mut() else {
        return false;
    };

    if let Err(err) = w.watch(common_git_dir, RecursiveMode::NonRecursive) {
        eprintln!(
            "Failed to watch git metadata dir '{}': {err}",
            common_git_dir.display()
        );
        return false;
    }

    let worktrees_dir = common_git_dir.join("worktrees");
    if worktrees_dir.is_dir() {
        if let Err(err) = w.watch(&worktrees_dir, RecursiveMode::Recursive) {
            eprintln!(
                "Failed to watch git worktrees dir '{}': {err}",
                worktrees_dir.display()
            );
            return false;
        }
        return true;
    }

    false
}

fn unwatch_common_dir(
    watcher: &mut Option<RecommendedWatcher>,
    common_git_dir: &Path,
    watching_worktrees: bool,
) {
    let Some(w) = watcher.as_mut() else {
        return;
    };

    if watching_worktrees {
        let _ = w.unwatch(&common_git_dir.join("worktrees"));
    }
    let _ = w.unwatch(common_git_dir);
}

fn sync_worktrees_subwatch(
    watcher: &mut Option<RecommendedWatcher>,
    common_git_dir: &Path,
    entry: &mut WatchedCommonDir,
) {
    let Some(w) = watcher.as_mut() else {
        return;
    };

    let worktrees_dir = common_git_dir.join("worktrees");
    let exists = worktrees_dir.is_dir();

    if exists && !entry.watching_worktrees {
        match w.watch(&worktrees_dir, RecursiveMode::Recursive) {
            Ok(()) => entry.watching_worktrees = true,
            Err(err) => eprintln!(
                "Failed to attach watch for '{}': {err}",
                worktrees_dir.display()
            ),
        }
    } else if !exists && entry.watching_worktrees {
        let _ = w.unwatch(&worktrees_dir);
        entry.watching_worktrees = false;
    }
}

fn next_pending_deadline(deadlines: &HashMap<PathBuf, Instant>) -> Option<Instant> {
    deadlines.values().copied().min()
}

async fn run_coordinator(
    app: AppHandle,
    mut watcher: Option<RecommendedWatcher>,
    self_tx: mpsc::UnboundedSender<CoordinatorMsg>,
    mut rx: mpsc::UnboundedReceiver<CoordinatorMsg>,
) {
    let mut watched_dirs: HashMap<PathBuf, WatchedCommonDir> = HashMap::new();
    let mut pending_deadlines: HashMap<PathBuf, Instant> = HashMap::new();
    let mut last_emitted: HashMap<String, RepoInfo> = HashMap::new();
    let mut latest_sync_generation: u64 = 0;

    loop {
        let maybe_msg = match next_pending_deadline(&pending_deadlines) {
            Some(deadline) => match tokio::time::timeout_at(deadline, rx.recv()).await {
                Ok(Some(msg)) => Some(msg),
                Ok(None) => break,
                Err(_) => None,
            },
            None => match rx.recv().await {
                Some(msg) => Some(msg),
                None => break,
            },
        };

        if let Some(msg) = maybe_msg {
            match msg {
                CoordinatorMsg::FsEvent(paths) => {
                    let mut dirty_dirs: Vec<PathBuf> = Vec::new();
                    for path in &paths {
                        for common_dir in watched_dirs.keys() {
                            if is_relevant_git_metadata_path(common_dir, path)
                                && !dirty_dirs.iter().any(|d| d == common_dir)
                            {
                                dirty_dirs.push(common_dir.clone());
                            }
                        }
                    }

                    if !dirty_dirs.is_empty() {
                        let deadline = Instant::now() + DEBOUNCE_WINDOW;
                        for dir in dirty_dirs {
                            if let Some(entry) = watched_dirs.get_mut(&dir) {
                                sync_worktrees_subwatch(&mut watcher, &dir, entry);
                                pending_deadlines.insert(dir, deadline);
                            }
                        }
                    }
                }

                CoordinatorMsg::SyncResolved {
                    generation,
                    desired,
                    active_project_ids,
                } => {
                    if generation < latest_sync_generation {
                        continue;
                    }
                    latest_sync_generation = generation;

                    let diff = compute_watch_diff(&watched_dirs, &desired);
                    for dir in diff.to_unwatch {
                        if let Some(removed) = watched_dirs.remove(&dir) {
                            unwatch_common_dir(&mut watcher, &dir, removed.watching_worktrees);
                        }
                        pending_deadlines.remove(&dir);
                    }

                    for dir in diff.to_watch {
                        let watching_worktrees = watch_common_dir(&mut watcher, &dir);
                        watched_dirs.insert(
                            dir,
                            WatchedCommonDir {
                                watching_worktrees,
                                projects: Vec::new(),
                            },
                        );
                    }

                    for (dir, projects) in desired {
                        if let Some(entry) = watched_dirs.get_mut(&dir) {
                            entry.projects = projects;
                            sync_worktrees_subwatch(&mut watcher, &dir, entry);
                        }
                    }

                    last_emitted.retain(|id, _| active_project_ids.contains(id));
                }

                CoordinatorMsg::AttachAndEmit {
                    project,
                    common_git_dir,
                    repo_info,
                } => {
                    if let Some(entry) = watched_dirs.get_mut(&common_git_dir) {
                        if !entry
                            .projects
                            .iter()
                            .any(|p| p.project_id == project.project_id)
                        {
                            entry.projects.push(project.clone());
                        }
                        sync_worktrees_subwatch(&mut watcher, &common_git_dir, entry);
                    } else {
                        let watching_worktrees = watch_common_dir(&mut watcher, &common_git_dir);
                        watched_dirs.insert(
                            common_git_dir,
                            WatchedCommonDir {
                                watching_worktrees,
                                projects: vec![project.clone()],
                            },
                        );
                    }

                    if update_cache_and_should_emit(
                        &mut last_emitted,
                        &project.project_id,
                        &repo_info,
                    ) {
                        let _ = app.emit(
                            GIT_REPO_UPDATED_EVENT,
                            GitRepoUpdatedPayload {
                                project_id: project.project_id,
                                repo_info,
                            },
                        );
                    }
                }

                CoordinatorMsg::InspectionDone {
                    common_git_dir,
                    results,
                } => {
                    let Some(entry) = watched_dirs.get_mut(&common_git_dir) else {
                        continue;
                    };

                    let valid_ids: HashSet<&str> = entry
                        .projects
                        .iter()
                        .map(|p| p.project_id.as_str())
                        .collect();

                    let mut any_still_git = false;
                    for (project_id, repo_info) in results {
                        if !valid_ids.contains(project_id.as_str()) {
                            continue;
                        }
                        if repo_info.is_git_repo {
                            any_still_git = true;
                        }
                        if update_cache_and_should_emit(&mut last_emitted, &project_id, &repo_info)
                        {
                            let _ = app.emit(
                                GIT_REPO_UPDATED_EVENT,
                                GitRepoUpdatedPayload {
                                    project_id,
                                    repo_info,
                                },
                            );
                        }
                    }

                    if !any_still_git && !common_git_dir.exists() {
                        if let Some(removed) = watched_dirs.remove(&common_git_dir) {
                            unwatch_common_dir(
                                &mut watcher,
                                &common_git_dir,
                                removed.watching_worktrees,
                            );
                        }
                        pending_deadlines.remove(&common_git_dir);
                    } else if let Some(entry) = watched_dirs.get_mut(&common_git_dir) {
                        sync_worktrees_subwatch(&mut watcher, &common_git_dir, entry);
                    }
                }

                CoordinatorMsg::Shutdown => {
                    drop(watcher);
                    watched_dirs.clear();
                    pending_deadlines.clear();
                    break;
                }
            }
            continue;
        }

        let now = Instant::now();
        let due_dirs: Vec<PathBuf> = pending_deadlines
            .iter()
            .filter_map(|(dir, deadline)| (*deadline <= now).then(|| dir.clone()))
            .collect();

        for dir in due_dirs {
            pending_deadlines.remove(&dir);
            let Some(entry) = watched_dirs.get_mut(&dir) else {
                continue;
            };
            sync_worktrees_subwatch(&mut watcher, &dir, entry);
            let projects = entry.projects.clone();
            let tx = self_tx.clone();

            tauri::async_runtime::spawn(async move {
                let results = tauri::async_runtime::spawn_blocking(move || {
                    projects
                        .into_iter()
                        .map(|p| {
                            let info = inspect_repo_sync(&p.path);
                            (p.project_id, info)
                        })
                        .collect::<Vec<_>>()
                })
                .await;

                if let Ok(results) = results {
                    let _ = tx.send(CoordinatorMsg::InspectionDone {
                        common_git_dir: dir,
                        results,
                    });
                }
            });
        }
    }
}

/// Checks whether a previously non-Git folder now contains `.git` using a fast
/// filesystem metadata check (zero `git` subprocesses when `.git` is absent).
/// Only when `.git` exists does it resolve the common Git directory and inspect the repo.
pub(crate) fn probe_non_git_project_sync(
    project: &WatchedProjectInput,
) -> Option<(PathBuf, RepoInfo)> {
    let git_marker = Path::new(&project.path).join(".git");
    if !git_marker.exists() {
        return None;
    }

    let common_git_dir = resolve_git_common_dir(&project.path)?;
    let info = inspect_repo_sync(&project.path);
    info.is_git_repo.then_some((common_git_dir, info))
}

#[tauri::command]
pub async fn git_sync_watchers(
    projects: Vec<WatchedProjectInput>,
    watcher: State<'_, GitWatcher>,
) -> Result<(), String> {
    let generation = watcher.sync_generation.fetch_add(1, Ordering::SeqCst) + 1;
    let tx = watcher.tx.clone();

    let (desired, active_project_ids) = tauri::async_runtime::spawn_blocking(move || {
        let mut desired: HashMap<PathBuf, Vec<WatchedProjectInput>> = HashMap::new();
        let mut active_ids: HashSet<String> = HashSet::with_capacity(projects.len());

        for project in projects {
            active_ids.insert(project.project_id.clone());
            if let Some(common_git_dir) = resolve_git_common_dir(&project.path) {
                desired.entry(common_git_dir).or_default().push(project);
            }
        }

        (desired, active_ids)
    })
    .await
    .map_err(|e| format!("Failed to resolve git watchers: {e}"))?;

    let _ = tx.send(CoordinatorMsg::SyncResolved {
        generation,
        desired,
        active_project_ids,
    });

    Ok(())
}

#[tauri::command]
pub async fn git_probe_non_git_projects(
    projects: Vec<WatchedProjectInput>,
    watcher: State<'_, GitWatcher>,
) -> Result<(), String> {
    if projects.is_empty() {
        return Ok(());
    }

    let tx = watcher.tx.clone();
    let discovered = tauri::async_runtime::spawn_blocking(move || {
        let mut found = Vec::new();
        for project in projects {
            if let Some((common_git_dir, repo_info)) = probe_non_git_project_sync(&project) {
                found.push((project, common_git_dir, repo_info));
            }
        }
        found
    })
    .await
    .map_err(|e| format!("Failed to probe non-git projects: {e}"))?;

    for (project, common_git_dir, repo_info) in discovered {
        let _ = tx.send(CoordinatorMsg::AttachAndEmit {
            project,
            common_git_dir,
            repo_info,
        });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::WorktreeInfo;
    use std::process::Command;

    #[test]
    fn filters_only_relevant_git_metadata_paths() {
        let unique = format!(
            "orca-lite-filter-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let git_dir = std::env::temp_dir().join(unique).join(".git");
        std::fs::create_dir_all(&git_dir).expect("create temp .git");

        // Relevant paths
        assert!(is_relevant_git_metadata_path(&git_dir, &git_dir.join("HEAD")));
        assert!(is_relevant_git_metadata_path(
            &git_dir,
            &git_dir.join("worktrees")
        ));
        assert!(is_relevant_git_metadata_path(
            &git_dir,
            &git_dir.join("worktrees").join("feat-auth")
        ));
        assert!(is_relevant_git_metadata_path(
            &git_dir,
            &git_dir.join("worktrees").join("feat-auth").join("HEAD")
        ));
        assert!(is_relevant_git_metadata_path(
            &git_dir,
            &git_dir.join("worktrees").join("feat-auth").join("gitdir")
        ));

        // Ignored noise & lockfiles
        assert!(!is_relevant_git_metadata_path(&git_dir, &git_dir));
        assert!(!is_relevant_git_metadata_path(
            &git_dir,
            &git_dir.join("HEAD.lock")
        ));
        assert!(!is_relevant_git_metadata_path(
            &git_dir,
            &git_dir.join("index")
        ));
        assert!(!is_relevant_git_metadata_path(
            &git_dir,
            &git_dir.join("index.lock")
        ));
        assert!(!is_relevant_git_metadata_path(
            &git_dir,
            &git_dir.join("objects").join("ab").join("cdef1234")
        ));
        assert!(!is_relevant_git_metadata_path(
            &git_dir,
            &git_dir.join("refs").join("heads").join("main")
        ));
        assert!(!is_relevant_git_metadata_path(
            &git_dir,
            &git_dir.join("logs").join("HEAD")
        ));
        assert!(!is_relevant_git_metadata_path(
            &git_dir,
            &git_dir.join("worktrees").join("feat-auth").join("HEAD.lock")
        ));
        assert!(!is_relevant_git_metadata_path(
            &git_dir,
            &git_dir.join("worktrees").join("feat-auth").join("index")
        ));
        assert!(!is_relevant_git_metadata_path(
            &git_dir,
            &git_dir
                .join("worktrees")
                .join("feat-auth")
                .join("logs")
                .join("HEAD")
        ));

        // Unrelated path outside common_git_dir
        assert!(!is_relevant_git_metadata_path(
            &git_dir,
            Path::new("/completely/other/HEAD")
        ));

        // Deleting .git itself triggers an update
        std::fs::remove_dir_all(git_dir.parent().expect("parent")).expect("cleanup");
        assert!(is_relevant_git_metadata_path(&git_dir, &git_dir));
    }

    #[test]
    fn deduplicates_unchanged_repo_info_cache_entries() {
        let mut cache = HashMap::new();
        let initial = RepoInfo {
            is_git_repo: true,
            current_branch: Some("main".to_string()),
            worktrees_dir: Some("/repo.worktrees".to_string()),
            worktrees: vec![WorktreeInfo {
                path: "/repo".to_string(),
                head: "11111111".to_string(),
                branch: Some("main".to_string()),
                is_main: true,
                is_detached: false,
            }],
        };

        assert!(update_cache_and_should_emit(&mut cache, "p1", &initial));
        assert!(!update_cache_and_should_emit(&mut cache, "p1", &initial));

        let mut updated = initial.clone();
        updated.current_branch = Some("feat/watch".to_string());
        updated.worktrees[0].branch = Some("feat/watch".to_string());
        assert!(update_cache_and_should_emit(&mut cache, "p1", &updated));
        assert!(!update_cache_and_should_emit(&mut cache, "p1", &updated));
    }

    #[test]
    fn computes_watch_map_diff_cleanly() {
        let dir_a = PathBuf::from("/repos/a/.git");
        let dir_b = PathBuf::from("/repos/b/.git");
        let dir_c = PathBuf::from("/repos/c/.git");

        let mut current = HashMap::new();
        current.insert(dir_a.clone(), WatchedCommonDir::default());
        current.insert(dir_b.clone(), WatchedCommonDir::default());

        let mut desired = HashMap::new();
        desired.insert(dir_b.clone(), vec![]);
        desired.insert(dir_c.clone(), vec![]);

        let diff = compute_watch_diff(&current, &desired);
        assert_eq!(diff.to_unwatch, vec![dir_a]);
        assert_eq!(diff.to_watch, vec![dir_c]);
    }

    #[test]
    fn probes_non_git_folder_and_detects_git_init() {
        let unique = format!(
            "orca-lite-probe-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&dir).expect("create temp dir");

        let project = WatchedProjectInput {
            project_id: "proj_1".to_string(),
            path: dir.to_string_lossy().to_string(),
        };

        // Before git init: fast stat returns None without touching git
        assert!(probe_non_git_project_sync(&project).is_none());

        // After git init: probe discovers the common git dir and RepoInfo
        let status = Command::new("git")
            .current_dir(&dir)
            .args(["init", "-b", "main"])
            .status()
            .expect("run git init");
        assert!(status.success());

        let (common_dir, info) =
            probe_non_git_project_sync(&project).expect("should detect initialized repo");
        let expected_git_dir =
            crate::store::canonicalize_path_clean(&dir.join(".git")).expect("canonical .git");
        assert_eq!(common_dir, expected_git_dir);
        assert!(info.is_git_repo);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn watches_real_git_branch_and_worktree_lifecycle() {
        use std::sync::mpsc as std_mpsc;

        let unique = format!(
            "orca-lite-fsevents-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let root = std::env::temp_dir().join(unique);
        let repo_dir = root.join("repo");
        let wt_dir = root.join("wt-feat");
        let wt_moved_dir = root.join("wt-moved");
        std::fs::create_dir_all(&repo_dir).expect("create repo dir");

        let run_git = |cwd: &Path, args: &[&str]| {
            let out = Command::new("git")
                .current_dir(cwd)
                .env("GIT_TERMINAL_PROMPT", "0")
                .args(args)
                .output()
                .expect("spawn git");
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        };

        run_git(&repo_dir, &["init", "-b", "main"]);
        run_git(&repo_dir, &["config", "user.email", "test@example.com"]);
        run_git(&repo_dir, &["config", "user.name", "Test"]);
        run_git(&repo_dir, &["commit", "--allow-empty", "-m", "initial"]);

        let repo_str = repo_dir.to_string_lossy().to_string();
        let common_git_dir = resolve_git_common_dir(&repo_str).expect("resolve common git dir");

        let (tx, rx) = std_mpsc::channel::<Vec<PathBuf>>();
        let mut watcher = Some(
            notify::recommended_watcher(move |res: notify::Result<Event>| {
                if let Ok(event) = res {
                    if !matches!(event.kind, EventKind::Access(_)) && !event.paths.is_empty() {
                        let _ = tx.send(event.paths);
                    }
                }
            })
            .expect("create watcher"),
        );

        let mut entry = WatchedCommonDir {
            watching_worktrees: watch_common_dir(&mut watcher, &common_git_dir),
            projects: vec![WatchedProjectInput {
                project_id: "p1".to_string(),
                path: repo_str.clone(),
            }],
        };
        assert!(!entry.watching_worktrees);

        let wait_relevant = |rx: &std_mpsc::Receiver<Vec<PathBuf>>, common: &Path| -> bool {
            let deadline = std::time::Instant::now() + Duration::from_secs(3);
            while std::time::Instant::now() < deadline {
                let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                match rx.recv_timeout(remaining.min(Duration::from_millis(100))) {
                    Ok(paths) => {
                        if paths
                            .iter()
                            .any(|p| is_relevant_git_metadata_path(common, p))
                        {
                            return true;
                        }
                    }
                    Err(std_mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(std_mpsc::RecvTimeoutError::Disconnected) => return false,
                }
            }
            false
        };

        // Drain any initial FSEvents delivery from git init/commit before watching
        std::thread::sleep(Duration::from_millis(300));
        while rx.try_recv().is_ok() {}

        // 1. Editing working-tree file should produce NO relevant event
        std::fs::write(repo_dir.join("hello.txt"), "hello world").expect("write file");
        std::thread::sleep(Duration::from_millis(350));
        while let Ok(paths) = rx.try_recv() {
            assert!(
                !paths
                    .iter()
                    .any(|p| is_relevant_git_metadata_path(&common_git_dir, p)),
                "unexpected relevant event for working-tree edit: {paths:?}"
            );
        }

        // 2. Switching branch in root worktree fires relevant HEAD event
        run_git(&repo_dir, &["switch", "-c", "feat/root-branch"]);
        assert!(
            wait_relevant(&rx, &common_git_dir),
            "expected relevant event after git switch in root"
        );
        let info = inspect_repo_sync(&repo_str);
        assert_eq!(info.current_branch.as_deref(), Some("feat/root-branch"));

        // Drain burst
        std::thread::sleep(Duration::from_millis(250));
        while rx.try_recv().is_ok() {}

        // 3. Adding first worktree creates .git/worktrees and fires relevant event
        let wt_str = wt_dir.to_string_lossy().to_string();
        run_git(&repo_dir, &["worktree", "add", "-b", "wt-branch", &wt_str]);
        assert!(
            wait_relevant(&rx, &common_git_dir),
            "expected relevant event after first git worktree add"
        );
        sync_worktrees_subwatch(&mut watcher, &common_git_dir, &mut entry);
        assert!(entry.watching_worktrees);
        let info = inspect_repo_sync(&repo_str);
        assert_eq!(info.worktrees.len(), 2);

        // Drain burst
        std::thread::sleep(Duration::from_millis(250));
        while rx.try_recv().is_ok() {}

        // 4. Switching branch inside linked worktree fires relevant worktrees/<name>/HEAD event
        run_git(&wt_dir, &["switch", "-c", "wt-branch-renamed"]);
        assert!(
            wait_relevant(&rx, &common_git_dir),
            "expected relevant event after git switch inside linked worktree"
        );
        let info = inspect_repo_sync(&repo_str);
        assert!(info
            .worktrees
            .iter()
            .any(|w| w.branch.as_deref() == Some("wt-branch-renamed")));

        // Drain burst
        std::thread::sleep(Duration::from_millis(250));
        while rx.try_recv().is_ok() {}

        // 5. Moving worktree fires relevant worktrees/<name>/gitdir event
        let wt_moved_str = wt_moved_dir.to_string_lossy().to_string();
        run_git(&repo_dir, &["worktree", "move", &wt_str, &wt_moved_str]);
        assert!(
            wait_relevant(&rx, &common_git_dir),
            "expected relevant event after git worktree move"
        );

        // Drain burst
        std::thread::sleep(Duration::from_millis(250));
        while rx.try_recv().is_ok() {}

        // 6. Removing worktree fires relevant event
        run_git(&repo_dir, &["worktree", "remove", "--force", &wt_moved_str]);
        assert!(
            wait_relevant(&rx, &common_git_dir),
            "expected relevant event after git worktree remove"
        );
        let info = inspect_repo_sync(&repo_str);
        assert_eq!(info.worktrees.len(), 1);

        drop(watcher);
        let _ = std::fs::remove_dir_all(&root);
    }
}

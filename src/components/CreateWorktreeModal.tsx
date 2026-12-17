import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDownToLine,
  Check,
  ChevronDown,
  Cloud,
  GitBranch,
  GitBranchPlus,
  Loader2,
  RefreshCw,
  Search,
  X,
} from "lucide-react";
import { gitFetch, gitListBranches, gitPull } from "../lib/tauri";
import type { GitBranchInfo, Project, RepoInfo } from "../types";
import { Modal } from "./Modal";

const MAX_RENDERED_BRANCHES = 150;

interface CreateWorktreeModalProps {
  project: Project;
  repoInfo: RepoInfo | null;
  onClose: () => void;
  onCreate: (branchName: string, baseRef?: string) => Promise<void>;
  onSyncRepo: () => void;
}

function sanitizePreview(branch: string): string {
  return branch
    .trim()
    .replace(/[^a-zA-Z0-9._-]/g, "-")
    .replace(/^-+|-+$/g, "");
}

function matchesBranchQuery(branch: GitBranchInfo, query: string): boolean {
  if (!query) return true;
  const q = query.toLowerCase();
  return (
    branch.name.toLowerCase().includes(q) ||
    branch.shortName.toLowerCase().includes(q)
  );
}

function findNextSelectableBranchIndex(
  suggestions: GitBranchInfo[],
  checkedOutBranches: Set<string>,
  currentIndex: number,
  delta: 1 | -1,
): number {
  const len = suggestions.length;
  if (len === 0) return -1;
  for (let step = 1; step <= len; step += 1) {
    const idx =
      currentIndex < 0
        ? delta === 1
          ? step - 1
          : len - step
        : (currentIndex + delta * step + len) % len;
    const item = suggestions[idx];
    if (item && (item.isRemote || !checkedOutBranches.has(item.name))) {
      return idx;
    }
  }
  return -1;
}

interface BaseBranchPickerProps {
  branches: GitBranchInfo[];
  value: string;
  currentBranch: string | null;
  disabled: boolean;
  onChange: (value: string) => void;
}

function BaseBranchPicker({
  branches,
  value,
  currentBranch,
  disabled,
  onChange,
}: BaseBranchPickerProps) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [highlightedIndex, setHighlightedIndex] = useState(0);

  const rootRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  const close = useCallback((restoreFocus = false) => {
    setOpen(false);
    setQuery("");
    setHighlightedIndex(0);
    if (restoreFocus) {
      triggerRef.current?.focus();
    }
  }, []);

  useEffect(() => {
    if (!open) return;
    searchInputRef.current?.focus();

    const onPointerDown = (e: PointerEvent) => {
      if (!rootRef.current?.contains(e.target as Node)) {
        close(false);
      }
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
    };
  }, [open, close]);

  const { options, totalMatches, localCount } = useMemo(() => {
    const trimmed = query.trim().toLowerCase();
    const includeHead =
      !trimmed ||
      "current head".includes(trimmed) ||
      (currentBranch?.toLowerCase().includes(trimmed) ?? false);

    const matchedLocal: GitBranchInfo[] = [];
    const matchedRemote: GitBranchInfo[] = [];

    for (const branch of branches) {
      if (!matchesBranchQuery(branch, trimmed)) continue;
      if (branch.isRemote) matchedRemote.push(branch);
      else matchedLocal.push(branch);
    }

    const total = matchedLocal.length + matchedRemote.length;
    const cappedLocal = matchedLocal.slice(0, MAX_RENDERED_BRANCHES);
    const remaining = Math.max(0, MAX_RENDERED_BRANCHES - cappedLocal.length);
    const cappedRemote = matchedRemote.slice(0, remaining);

    const flat: Array<{ value: string; branch: GitBranchInfo | null }> = [];
    if (includeHead) {
      flat.push({ value: "", branch: null });
    }
    for (const branch of cappedLocal) {
      flat.push({ value: branch.name, branch });
    }
    for (const branch of cappedRemote) {
      flat.push({ value: branch.name, branch });
    }

    return {
      options: flat,
      totalMatches: total,
      localCount: cappedLocal.length,
    };
  }, [branches, currentBranch, query]);

  useEffect(() => {
    setHighlightedIndex((prev) =>
      options.length === 0 ? -1 : Math.min(prev, options.length - 1),
    );
  }, [options.length]);

  useEffect(() => {
    if (!open || highlightedIndex < 0) return;
    const el = listRef.current?.querySelector<HTMLElement>(
      `[data-option-index="${highlightedIndex}"]`,
    );
    el?.scrollIntoView({ block: "nearest" });
  }, [open, highlightedIndex]);

  const selectedBranch = useMemo(
    () => (value ? branches.find((b) => b.name === value) ?? null : null),
    [branches, value],
  );

  const handleSelect = (nextValue: string) => {
    onChange(nextValue);
    close(true);
  };

  const handleSearchKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close(true);
      return;
    }
    if (e.key === "ArrowDown") {
      e.preventDefault();
      if (options.length > 0) {
        setHighlightedIndex((i) => (i + 1) % options.length);
      }
      return;
    }
    if (e.key === "ArrowUp") {
      e.preventDefault();
      if (options.length > 0) {
        setHighlightedIndex((i) => (i <= 0 ? options.length - 1 : i - 1));
      }
      return;
    }
    if (e.key === "Enter") {
      e.preventDefault();
      const target = options[highlightedIndex];
      if (target) {
        handleSelect(target.value);
      }
    }
  };

  const firstLocalIndex = options.findIndex(
    (o) => o.branch !== null && !o.branch.isRemote,
  );
  const firstRemoteIndex = options.findIndex(
    (o) => o.branch !== null && o.branch.isRemote,
  );
  const hiddenCount = Math.max(
    0,
    totalMatches - (options.length - (options[0]?.branch === null ? 1 : 0)),
  );

  return (
    <div ref={rootRef} className="relative">
      <div className="relative flex items-center">
        <button
          ref={triggerRef}
          type="button"
          disabled={disabled}
          onClick={() => {
            if (open) close(false);
            else setOpen(true);
          }}
          aria-haspopup="listbox"
          aria-expanded={open}
          className={`flex w-full items-center justify-between gap-2 rounded-[2px] border bg-input px-2.5 py-1.5 text-left font-mono text-xs text-fg outline-none transition disabled:opacity-60 ${
            open
              ? "border-accent"
              : "border-line hover:border-line-strong focus:border-accent"
          }`}
        >
          <span className="flex min-w-0 items-center gap-1.5 truncate">
            {value ? (
              <>
                {selectedBranch?.isRemote ? (
                  <Cloud className="h-3 w-3 shrink-0 text-fg-muted" />
                ) : (
                  <GitBranch className="h-3 w-3 shrink-0 text-fg-muted" />
                )}
                <span className="truncate">{value}</span>
                {selectedBranch?.isRemote && (
                  <span className="shrink-0 rounded-[2px] bg-badge px-1 py-px font-sans text-[10px] text-fg-muted">
                    remote
                  </span>
                )}
              </>
            ) : (
              <>
                <span className="font-sans text-fg">Current HEAD</span>
                {currentBranch && (
                  <span className="truncate text-fg-muted">
                    ({currentBranch})
                  </span>
                )}
              </>
            )}
          </span>
          <span className="flex shrink-0 items-center gap-1">
            {value && !disabled && (
              <span
                role="button"
                tabIndex={-1}
                title="Reset to Current HEAD"
                onClick={(e) => {
                  e.stopPropagation();
                  onChange("");
                }}
                className="rounded-[2px] p-0.5 text-fg-muted hover:bg-surface-hover hover:text-fg"
              >
                <X className="h-3 w-3" />
              </span>
            )}
            <ChevronDown
              className={`h-3.5 w-3.5 text-fg-muted transition-transform ${
                open ? "rotate-180" : ""
              }`}
            />
          </span>
        </button>
      </div>

      {open && (
        <div
          role="listbox"
          className="absolute left-0 right-0 top-full z-30 mt-1 overflow-hidden rounded-[4px] border border-line bg-surface shadow-xl"
        >
          <div className="flex items-center gap-2 border-b border-line-subtle px-2.5 py-1.5">
            <Search className="h-3.5 w-3.5 shrink-0 text-fg-muted" />
            <input
              ref={searchInputRef}
              type="text"
              value={query}
              onChange={(e) => {
                setQuery(e.target.value);
                setHighlightedIndex(0);
              }}
              onKeyDown={handleSearchKeyDown}
              placeholder="Search local & remote branches..."
              className="min-w-0 flex-1 bg-transparent text-xs text-fg outline-none placeholder:text-fg-muted"
            />
            {query && (
              <button
                type="button"
                onClick={() => {
                  setQuery("");
                  setHighlightedIndex(0);
                  searchInputRef.current?.focus();
                }}
                className="rounded-[2px] p-0.5 text-fg-muted hover:bg-surface-hover hover:text-fg"
              >
                <X className="h-3 w-3" />
              </button>
            )}
          </div>

          <div ref={listRef} className="max-h-52 overflow-y-auto py-1">
            {options.length === 0 ? (
              <div className="px-3 py-3 text-center text-xs text-fg-muted">
                No matching branches.
              </div>
            ) : (
              options.map((opt, idx) => {
                const isSelected = opt.value === value;
                const isHighlighted = idx === highlightedIndex;
                return (
                  <div key={opt.value || "__HEAD__"}>
                    {idx === firstLocalIndex && localCount > 0 && (
                      <div className="px-2.5 pb-0.5 pt-1.5 text-[10px] font-medium uppercase tracking-wider text-fg-muted">
                        Local
                      </div>
                    )}
                    {idx === firstRemoteIndex && (
                      <div className="px-2.5 pb-0.5 pt-1.5 text-[10px] font-medium uppercase tracking-wider text-fg-muted">
                        Remote
                      </div>
                    )}
                    <button
                      type="button"
                      role="option"
                      aria-selected={isSelected}
                      data-option-index={idx}
                      onMouseEnter={() => setHighlightedIndex(idx)}
                      onMouseDown={(e) => e.preventDefault()}
                      onClick={() => handleSelect(opt.value)}
                      className={`flex w-full items-center justify-between gap-2 px-2.5 py-1.5 text-left text-xs transition ${
                        isHighlighted
                          ? "bg-list-active text-list-active-fg"
                          : "text-fg hover:bg-surface-hover"
                      }`}
                    >
                      <span className="flex min-w-0 items-center gap-1.5 truncate">
                        {opt.branch === null ? (
                          <>
                            <span className="font-sans">Current HEAD</span>
                            {currentBranch && (
                              <span className="truncate font-mono text-[11px] opacity-70">
                                ({currentBranch})
                              </span>
                            )}
                          </>
                        ) : (
                          <>
                            {opt.branch.isRemote ? (
                              <Cloud className="h-3 w-3 shrink-0 opacity-70" />
                            ) : (
                              <GitBranch className="h-3 w-3 shrink-0 opacity-70" />
                            )}
                            <span className="truncate font-mono">
                              {opt.branch.name}
                            </span>
                            {opt.branch.isCurrent && (
                              <span className="shrink-0 rounded-[2px] bg-badge px-1 py-px text-[10px] text-fg-muted">
                                HEAD
                              </span>
                            )}
                          </>
                        )}
                      </span>
                      {isSelected && (
                        <Check className="h-3.5 w-3.5 shrink-0 opacity-90" />
                      )}
                    </button>
                  </div>
                );
              })
            )}
            {hiddenCount > 0 && (
              <div className="border-t border-line-subtle px-2.5 py-1.5 text-center text-[11px] text-fg-muted">
                +{hiddenCount} more — type to narrow results
              </div>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

export function CreateWorktreeModal({
  project,
  repoInfo,
  onClose,
  onCreate,
  onSyncRepo,
}: CreateWorktreeModalProps) {
  const [branchName, setBranchName] = useState("");
  const [baseRef, setBaseRef] = useState("");
  const [branches, setBranches] = useState<GitBranchInfo[]>([]);
  const [loadingBranches, setLoadingBranches] = useState(true);
  const [branchMenuOpen, setBranchMenuOpen] = useState(false);
  const [branchMenuExplicit, setBranchMenuExplicit] = useState(false);
  const [branchHighlightIdx, setBranchHighlightIdx] = useState(-1);
  const [syncing, setSyncing] = useState<"fetch" | "pull" | null>(null);
  const [syncNotice, setSyncNotice] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const branchFieldRef = useRef<HTMLDivElement>(null);
  const branchInputRef = useRef<HTMLInputElement>(null);
  const branchListRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let active = true;
    setLoadingBranches(true);
    gitListBranches(project.path)
      .then((list) => {
        if (active) setBranches(list);
      })
      .catch(() => {
        if (active) setBranches([]);
      })
      .finally(() => {
        if (active) setLoadingBranches(false);
      });
    return () => {
      active = false;
    };
  }, [project.path]);

  useEffect(() => {
    if (!branchMenuOpen) return;
    const onPointerDown = (e: PointerEvent) => {
      if (!branchFieldRef.current?.contains(e.target as Node)) {
        setBranchMenuOpen(false);
        setBranchMenuExplicit(false);
        setBranchHighlightIdx(-1);
      }
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
    };
  }, [branchMenuOpen]);

  const currentBranch = useMemo(
    () =>
      branches.find((b) => b.isCurrent)?.name ??
      repoInfo?.currentBranch ??
      null,
    [branches, repoInfo?.currentBranch],
  );

  const checkedOutBranches = useMemo(() => {
    const set = new Set<string>();
    for (const wt of repoInfo?.worktrees ?? []) {
      if (wt.branch) set.add(wt.branch);
    }
    return set;
  }, [repoInfo?.worktrees]);

  const localBranchSet = useMemo(() => {
    const set = new Set<string>();
    for (const b of branches) {
      if (!b.isRemote) set.add(b.name);
    }
    return set;
  }, [branches]);

  const trimmedBranch = branchName.trim();
  const localBranchExists =
    trimmedBranch.length > 0 && localBranchSet.has(trimmedBranch);
  const branchInWorktree =
    localBranchExists && checkedOutBranches.has(trimmedBranch);

  const selectedBaseBranch = useMemo(
    () => (baseRef ? branches.find((b) => b.name === baseRef) ?? null : null),
    [branches, baseRef],
  );

  const willTrackRemote =
    !localBranchExists &&
    selectedBaseBranch !== null &&
    selectedBaseBranch.isRemote &&
    selectedBaseBranch.shortName === trimmedBranch;

  const { branchSuggestions, totalSuggestionMatches } = useMemo(() => {
    const q = branchName.trim();
    const matched = branches.filter((b) => matchesBranchQuery(b, q));
    return {
      branchSuggestions: matched.slice(0, MAX_RENDERED_BRANCHES),
      totalSuggestionMatches: matched.length,
    };
  }, [branches, branchName]);

  const showBranchDropdown =
    branchMenuOpen &&
    (branchMenuExplicit ||
      (branchName.trim().length > 0 && branchSuggestions.length > 0));

  useEffect(() => {
    if (!showBranchDropdown || branchHighlightIdx < 0) return;
    const el = branchListRef.current?.querySelector<HTMLElement>(
      `[data-branch-index="${branchHighlightIdx}"]`,
    );
    el?.scrollIntoView({ block: "nearest" });
  }, [showBranchDropdown, branchHighlightIdx]);

  const selectSuggestedBranch = (branch: GitBranchInfo) => {
    if (!branch.isRemote && checkedOutBranches.has(branch.name)) {
      return;
    }
    if (branch.isRemote) {
      setBranchName(branch.shortName);
      setBaseRef(localBranchSet.has(branch.shortName) ? "" : branch.name);
    } else {
      setBranchName(branch.name);
      setBaseRef("");
    }
    setBranchMenuOpen(false);
    setBranchMenuExplicit(false);
    setBranchHighlightIdx(-1);
    setError(null);
  };

  const handleBranchInputKeyDown = (
    e: React.KeyboardEvent<HTMLInputElement>,
  ) => {
    if (e.key === "Escape" && showBranchDropdown) {
      e.preventDefault();
      e.stopPropagation();
      setBranchMenuOpen(false);
      setBranchMenuExplicit(false);
      setBranchHighlightIdx(-1);
      return;
    }
    if (e.key === "ArrowDown") {
      e.preventDefault();
      if (!branchMenuOpen) {
        setBranchMenuOpen(true);
        setBranchMenuExplicit(true);
        setBranchHighlightIdx(
          findNextSelectableBranchIndex(
            branchSuggestions,
            checkedOutBranches,
            -1,
            1,
          ),
        );
      } else {
        setBranchHighlightIdx((i) =>
          findNextSelectableBranchIndex(
            branchSuggestions,
            checkedOutBranches,
            i,
            1,
          ),
        );
      }
      return;
    }
    if (e.key === "ArrowUp" && showBranchDropdown) {
      e.preventDefault();
      setBranchHighlightIdx((i) =>
        findNextSelectableBranchIndex(
          branchSuggestions,
          checkedOutBranches,
          i,
          -1,
        ),
      );
      return;
    }
    if (
      e.key === "Enter" &&
      showBranchDropdown &&
      branchHighlightIdx >= 0 &&
      branchSuggestions[branchHighlightIdx]
    ) {
      e.preventDefault();
      selectSuggestedBranch(branchSuggestions[branchHighlightIdx]);
    }
  };

  const pullTarget = useMemo(() => {
    if (localBranchExists) return trimmedBranch;
    if (baseRef) return baseRef;
    return undefined;
  }, [localBranchExists, trimmedBranch, baseRef]);

  const pullTooltip = useMemo(() => {
    if (pullTarget) {
      const targetInfo = branches.find((b) => b.name === pullTarget);
      if (targetInfo?.isRemote) {
        return `Fetch latest "${pullTarget}"`;
      }
      return `Pull latest changes into "${pullTarget}" (--ff-only)`;
    }
    return `Pull latest changes into "${currentBranch ?? "current branch"}" (--ff-only)`;
  }, [pullTarget, branches, currentBranch]);

  const applySyncResult = (nextBranches: GitBranchInfo[], message: string) => {
    setBranches(nextBranches);
    if (baseRef && !nextBranches.some((b) => b.name === baseRef)) {
      setBaseRef("");
    }
    setSyncNotice(message);
    onSyncRepo();
  };

  const handleFetch = async () => {
    setSyncing("fetch");
    setError(null);
    setSyncNotice(null);
    try {
      const result = await gitFetch(project.path);
      applySyncResult(result.branches, result.message);
    } catch (err) {
      setError(String(err));
    } finally {
      setSyncing(null);
    }
  };

  const handlePull = async () => {
    setSyncing("pull");
    setError(null);
    setSyncNotice(null);
    try {
      const result = await gitPull(project.path, pullTarget);
      applySyncResult(result.branches, result.message);
    } catch (err) {
      setError(String(err));
    } finally {
      setSyncing(null);
    }
  };

  const worktreesDir = repoInfo?.worktreesDir ?? null;
  const folderSlug = sanitizePreview(branchName) || "<branch>";
  const pathSep = worktreesDir?.includes("\\") ? "\\" : "/";
  const previewPath = worktreesDir
    ? `${worktreesDir}${pathSep}${folderSlug}`
    : `../${project.name}.worktrees/${folderSlug}`;

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!trimmedBranch) {
      setError("Enter a branch name.");
      return;
    }
    if (branchInWorktree) {
      setError(
        `Branch "${trimmedBranch}" is already checked out in another worktree.`,
      );
      return;
    }

    setLoading(true);
    setError(null);
    try {
      await onCreate(
        trimmedBranch,
        localBranchExists ? undefined : baseRef || undefined,
      );
      onClose();
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  };

  const busy = loading || syncing !== null;
  const hiddenSuggestions = Math.max(
    0,
    totalSuggestionMatches - branchSuggestions.length,
  );

  return (
    <Modal
      title={`New Git Worktree — ${project.emoji ? `${project.emoji} ` : ""}${project.name}`}
      icon={<GitBranchPlus className="h-4 w-4 text-worktree-icon" />}
      error={error}
      onClose={onClose}
    >
      <form onSubmit={handleSubmit} className="space-y-4">
        <div className="flex items-center justify-between gap-2 rounded-[3px] border border-line-subtle bg-input/50 px-2.5 py-1.5">
          <div className="flex min-w-0 items-center gap-1.5 text-[11px]">
            {syncNotice ? (
              <>
                <Check className="h-3.5 w-3.5 shrink-0 text-worktree-icon" />
                <span className="truncate text-fg-secondary" title={syncNotice}>
                  {syncNotice}
                </span>
              </>
            ) : (
              <>
                <GitBranch className="h-3.5 w-3.5 shrink-0 text-fg-muted" />
                <span className="truncate font-mono text-fg-muted">
                  {currentBranch ?? "HEAD"}
                </span>
              </>
            )}
          </div>

          <div className="flex shrink-0 items-center gap-1.5">
            <button
              type="button"
              onClick={handleFetch}
              disabled={busy}
              title="Run git fetch --all --prune"
              className="inline-flex items-center gap-1 rounded-[2px] border border-line bg-surface px-2 py-1 text-[11px] font-medium text-fg-secondary transition hover:bg-surface-hover hover:text-fg disabled:opacity-50"
            >
              <RefreshCw
                className={`h-3 w-3 ${syncing === "fetch" ? "animate-spin" : ""}`}
              />
              <span>Fetch</span>
            </button>
            <button
              type="button"
              onClick={handlePull}
              disabled={busy}
              title={pullTooltip}
              className="inline-flex items-center gap-1 rounded-[2px] border border-line bg-surface px-2 py-1 text-[11px] font-medium text-fg-secondary transition hover:bg-surface-hover hover:text-fg disabled:opacity-50"
            >
              {syncing === "pull" ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : (
                <ArrowDownToLine className="h-3 w-3" />
              )}
              <span>Pull</span>
            </button>
          </div>
        </div>

        <div ref={branchFieldRef} className="relative">
          <div className="mb-1.5 flex items-center justify-between">
            <label className="block text-xs font-medium text-fg-secondary">
              Branch name
            </label>
            {branches.length > 0 && (
              <span className="text-[11px] text-fg-muted">
                {branches.length} {branches.length === 1 ? "branch" : "branches"}
              </span>
            )}
          </div>

          <div className="relative flex items-center">
            <input
              ref={branchInputRef}
              autoFocus
              type="text"
              value={branchName}
              disabled={busy}
              onChange={(e) => {
                setBranchName(e.target.value);
                setBranchMenuOpen(true);
                setBranchMenuExplicit(false);
                setBranchHighlightIdx(-1);
              }}
              onKeyDown={handleBranchInputKeyDown}
              placeholder="Type a new branch or search existing..."
              className="w-full rounded-[2px] border border-line bg-input py-1.5 pl-2.5 pr-12 font-mono text-xs text-fg outline-none focus:border-accent disabled:opacity-60"
            />
            <div className="absolute right-1 flex items-center gap-0.5">
              {branchName && !busy && (
                <button
                  type="button"
                  tabIndex={-1}
                  title="Clear branch name"
                  onClick={() => {
                    setBranchName("");
                    setBranchHighlightIdx(-1);
                    branchInputRef.current?.focus();
                  }}
                  className="rounded-[2px] p-1 text-fg-muted hover:bg-surface-hover hover:text-fg"
                >
                  <X className="h-3 w-3" />
                </button>
              )}
              <button
                type="button"
                tabIndex={-1}
                disabled={busy}
                title="Browse & search branches"
                onClick={() => {
                  if (showBranchDropdown) {
                    setBranchMenuOpen(false);
                    setBranchMenuExplicit(false);
                    setBranchHighlightIdx(-1);
                  } else {
                    setBranchMenuOpen(true);
                    setBranchMenuExplicit(true);
                    setBranchHighlightIdx(-1);
                    branchInputRef.current?.focus();
                  }
                }}
                className="rounded-[2px] p-1 text-fg-muted hover:bg-surface-hover hover:text-fg disabled:opacity-50"
              >
                <ChevronDown
                  className={`h-3.5 w-3.5 transition-transform ${
                    showBranchDropdown ? "rotate-180" : ""
                  }`}
                />
              </button>
            </div>
          </div>

          {showBranchDropdown && (
            <div
              ref={branchListRef}
              role="listbox"
              className="absolute left-0 right-0 top-full z-30 mt-1 max-h-52 overflow-y-auto rounded-[4px] border border-line bg-surface py-1 shadow-xl"
            >
              {loadingBranches ? (
                <div className="flex items-center justify-center gap-1.5 px-3 py-3 text-xs text-fg-muted">
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  <span>Loading branches...</span>
                </div>
              ) : branchSuggestions.length === 0 ? (
                <div className="px-3 py-3 text-center text-xs text-fg-muted">
                  No existing branches match &ldquo;{branchName.trim()}&rdquo;.
                </div>
              ) : (
                <>
                  {branchSuggestions.map((b, idx) => {
                    const inWorktree =
                      !b.isRemote && checkedOutBranches.has(b.name);
                    const isHighlighted = idx === branchHighlightIdx;
                    return (
                      <button
                        key={`${b.isRemote ? "r" : "l"}:${b.name}`}
                        type="button"
                        role="option"
                        aria-selected={isHighlighted}
                        aria-disabled={inWorktree}
                        data-branch-index={idx}
                        disabled={inWorktree}
                        title={
                          inWorktree
                            ? "Already checked out in a worktree"
                            : b.isRemote
                              ? `Checkout local "${b.shortName}" tracking "${b.name}"`
                              : `Checkout existing local branch "${b.name}"`
                        }
                        onMouseEnter={() =>
                          setBranchHighlightIdx(inWorktree ? -1 : idx)
                        }
                        onMouseDown={(e) => e.preventDefault()}
                        onClick={() => selectSuggestedBranch(b)}
                        className={`flex w-full items-center justify-between gap-2 px-2.5 py-1.5 text-left text-xs transition ${
                          inWorktree
                            ? "cursor-not-allowed text-fg-muted opacity-55"
                            : isHighlighted
                              ? "bg-list-active text-list-active-fg"
                              : "text-fg hover:bg-surface-hover"
                        }`}
                      >
                        <span className="flex min-w-0 items-center gap-1.5 truncate">
                          {b.isRemote ? (
                            <Cloud className="h-3 w-3 shrink-0 opacity-70" />
                          ) : (
                            <GitBranch className="h-3 w-3 shrink-0 opacity-70" />
                          )}
                          <span className="truncate font-mono">{b.name}</span>
                        </span>
                        <span className="flex shrink-0 items-center gap-1">
                          {inWorktree && (
                            <span className="rounded-[2px] bg-badge px-1 py-px text-[10px] text-fg-muted">
                              in worktree
                            </span>
                          )}
                          {b.isCurrent && !inWorktree && (
                            <span className="rounded-[2px] bg-badge px-1 py-px text-[10px] text-fg-muted">
                              HEAD
                            </span>
                          )}
                          {b.isRemote && (
                            <span className="rounded-[2px] bg-badge px-1 py-px text-[10px] text-fg-muted">
                              remote
                            </span>
                          )}
                        </span>
                      </button>
                    );
                  })}
                  {hiddenSuggestions > 0 && (
                    <div className="border-t border-line-subtle px-2.5 py-1.5 text-center text-[11px] text-fg-muted">
                      +{hiddenSuggestions} more — keep typing to filter
                    </div>
                  )}
                </>
              )}
            </div>
          )}

          {branchInWorktree ? (
            <p className="mt-1 text-[11px] text-danger-text">
              Already checked out in another worktree. Pick another branch or
              enter a new name.
            </p>
          ) : localBranchExists ? (
            <p className="mt-1 text-[11px] text-accent-text">
              Existing local branch — will be checked out directly.
            </p>
          ) : willTrackRemote ? (
            <p className="mt-1 text-[11px] text-accent-text">
              Will create local branch{" "}
              <span className="font-mono">{trimmedBranch}</span> tracking{" "}
              <span className="font-mono">{baseRef}</span>.
            </p>
          ) : null}
        </div>

        {!localBranchExists && branches.length > 0 && (
          <div>
            <label className="mb-1.5 block text-xs font-medium text-fg-secondary">
              Base branch (optional)
            </label>
            <BaseBranchPicker
              branches={branches}
              value={baseRef}
              currentBranch={currentBranch}
              disabled={busy}
              onChange={setBaseRef}
            />
          </div>
        )}

        <div
          className="truncate rounded-[3px] border border-line-subtle bg-input/60 px-2.5 py-1.5 text-[11px] text-fg-muted"
          title={previewPath}
        >
          <span className="text-fg-muted">Destination: </span>
          <span className="font-mono text-fg-secondary">{previewPath}</span>
        </div>

        <div className="flex items-center justify-end gap-2 pt-1">
          <button
            type="button"
            onClick={onClose}
            disabled={busy}
            className="rounded-[2px] border border-line bg-surface px-3 py-1.5 text-xs font-medium text-fg transition hover:bg-surface-hover disabled:opacity-60"
          >
            Cancel
          </button>
          <button
            type="submit"
            disabled={busy || branchInWorktree}
            className="inline-flex items-center gap-1.5 rounded-[2px] bg-accent px-3.5 py-1.5 text-xs font-medium text-accent-fg transition hover:bg-accent-hover disabled:opacity-60"
          >
            {loading && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
            Create worktree
          </button>
        </div>
      </form>
    </Modal>
  );
}

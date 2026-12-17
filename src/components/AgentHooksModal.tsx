import { useEffect, useState } from "react";
import { Bell, BellOff, Bot, Check, Loader2, Plug, Trash2 } from "lucide-react";
import {
  ensureNotificationPermission,
  getAgentIntegrations,
  installAgentHook,
  uninstallAgentHook,
} from "../lib/tauri";
import { useAppStore } from "../store/useAppStore";
import type { AgentIntegrationInfo } from "../types";
import { Modal } from "./Modal";

interface AgentHooksModalProps {
  onClose: () => void;
}

export function AgentHooksModal({ onClose }: AgentHooksModalProps) {
  const agentNotifications = useAppStore((s) => s.agentNotifications);
  const [integrations, setIntegrations] = useState<AgentIntegrationInfo[]>([]);
  const [loading, setLoading] = useState(true);
  const [busyAgentId, setBusyAgentId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    getAgentIntegrations()
      .then((res) => {
        if (!cancelled) {
          setIntegrations(res);
          setError(null);
        }
      })
      .catch((err) => {
        if (!cancelled) {
          setError(String(err));
        }
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const handleToggle = async (agentId: string, installed: boolean) => {
    setBusyAgentId(agentId);
    setError(null);
    try {
      const updated = installed
        ? await uninstallAgentHook(agentId)
        : await installAgentHook(agentId);
      setIntegrations(updated);
      const agent = updated.find((item) => item.id === agentId);
      useAppStore
        .getState()
        .showToast(
          installed
            ? `${agent?.name ?? agentId} hooks removed.`
            : `${agent?.name ?? agentId} hooks installed.`,
        );
    } catch (err) {
      setError(String(err));
    } finally {
      setBusyAgentId(null);
    }
  };

  const handleToggleNotifications = async () => {
    const next = !agentNotifications;
    useAppStore.getState().setAgentNotifications(next);
    if (next) {
      const granted = await ensureNotificationPermission(true);
      if (!granted) {
        useAppStore
          .getState()
          .showToast(
            "Desktop notifications are blocked in your system settings.",
          );
      }
    }
  };

  return (
    <Modal
      title="Agent Status (Hooks)"
      icon={<Bot className="h-4 w-4 text-accent-icon" />}
      error={error}
      onClose={onClose}
    >
      <div className="space-y-4">
        <p className="text-xs leading-relaxed text-fg-muted">
          Install official hooks to accurately detect when an agent is{" "}
          <span className="text-accent-text">working</span>,{" "}
          <span className="text-amber-500">waiting for input</span>, or{" "}
          <span className="text-emerald-500">done</span>. Outside Orca Lite, the
          hooks are a no-op.
        </p>

        {loading ? (
          <div className="flex items-center justify-center gap-2 py-6 text-xs text-fg-muted">
            <Loader2 className="h-4 w-4 animate-spin" />
            Checking integrations...
          </div>
        ) : (
          <div className="space-y-2">
            {integrations.map((agent) => {
              const isBusy = busyAgentId === agent.id;

              return (
                <div
                  key={agent.id}
                  className="flex items-center justify-between gap-3 rounded-[4px] border border-line-subtle bg-input/60 px-3 py-2.5"
                >
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <span className="text-xs font-semibold text-fg">
                        {agent.name}
                      </span>
                      {agent.installed ? (
                        <span className="inline-flex items-center gap-1 rounded-full bg-emerald-500/15 px-1.5 py-0.5 text-[10px] font-medium text-emerald-500">
                          <Check className="h-2.5 w-2.5" />
                          Installed
                        </span>
                      ) : agent.detected ? (
                        <span className="rounded-full bg-badge px-1.5 py-0.5 text-[10px] text-fg-muted">
                          Detected
                        </span>
                      ) : null}
                    </div>
                    <div
                      className="mt-0.5 truncate font-mono text-[10px] text-fg-muted"
                      title={agent.configPath}
                    >
                      {agent.configPath}
                    </div>
                  </div>

                  <button
                    type="button"
                    disabled={busyAgentId !== null}
                    onClick={() => handleToggle(agent.id, agent.installed)}
                    className={`inline-flex shrink-0 items-center gap-1.5 rounded-[2px] px-2.5 py-1 text-xs font-medium transition disabled:opacity-50 ${
                      agent.installed
                        ? "border border-line bg-surface text-fg-secondary hover:border-danger-text/40 hover:bg-danger-soft hover:text-danger-text"
                        : "bg-accent text-accent-fg hover:bg-accent-hover"
                    }`}
                  >
                    {isBusy ? (
                      <Loader2 className="h-3 w-3 animate-spin" />
                    ) : agent.installed ? (
                      <Trash2 className="h-3 w-3" />
                    ) : (
                      <Plug className="h-3 w-3" />
                    )}
                    <span>{agent.installed ? "Remove" : "Install"}</span>
                  </button>
                </div>
              );
            })}
          </div>
        )}

        <div className="flex items-center justify-between gap-3 rounded-[4px] border border-line-subtle bg-input/60 px-3 py-2.5">
          <div className="flex min-w-0 items-start gap-2.5">
            {agentNotifications ? (
              <Bell className="mt-0.5 h-3.5 w-3.5 shrink-0 text-accent-icon" />
            ) : (
              <BellOff className="mt-0.5 h-3.5 w-3.5 shrink-0 text-fg-muted" />
            )}
            <div className="min-w-0">
              <div className="text-xs font-semibold text-fg">
                Desktop notifications
              </div>
              <p className="mt-0.5 text-[11px] leading-relaxed text-fg-muted">
                Alert when an agent finishes or waits for input in a background
                tab or unfocused window.
              </p>
            </div>
          </div>

          <button
            type="button"
            role="switch"
            aria-checked={agentNotifications}
            onClick={handleToggleNotifications}
            className={`relative inline-flex h-5 w-9 shrink-0 items-center rounded-full transition-colors ${
              agentNotifications ? "bg-accent" : "bg-line"
            }`}
          >
            <span
              className={`inline-block h-3.5 w-3.5 rounded-full bg-white transition-transform ${
                agentNotifications ? "translate-x-[18px]" : "translate-x-[3px]"
              }`}
            />
          </button>
        </div>

        <div className="rounded-[4px] border border-line-subtle bg-header/70 px-3 py-2.5 text-[11px] leading-relaxed text-fg-muted">
          <div className="font-medium text-fg-secondary">
            Automatic fallback enabled
          </div>
          <p className="mt-0.5">
            Other agents without configured hooks still work automatically via
            native terminal signals (OSC 9/777 notifications, OSC 9;4 progress,
            title spinner, and bell).
          </p>
        </div>

        <div className="flex items-center justify-end pt-1">
          <button
            type="button"
            onClick={onClose}
            className="rounded-[2px] border border-line bg-surface px-3 py-1.5 text-xs font-medium text-fg transition hover:bg-surface-hover"
          >
            Close
          </button>
        </div>
      </div>
    </Modal>
  );
}

import { useEffect, useState } from "react";
import { Bot, Check, Loader2, Plug, Trash2 } from "lucide-react";
import {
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
            ? `Hooks de ${agent?.name ?? agentId} removidos.`
            : `Hooks de ${agent?.name ?? agentId} instalados.`,
        );
    } catch (err) {
      setError(String(err));
    } finally {
      setBusyAgentId(null);
    }
  };

  return (
    <Modal
      title="Status de Agentes (Hooks)"
      icon={<Bot className="h-4 w-4 text-accent-icon" />}
      error={error}
      onClose={onClose}
    >
      <div className="space-y-4">
        <p className="text-xs leading-relaxed text-fg-muted">
          Instale os hooks oficiais para detectar com precisão quando um agente
          está <span className="text-accent-text">trabalhando</span>,{" "}
          <span className="text-amber-500">aguardando resposta</span> ou{" "}
          <span className="text-emerald-500">concluído</span>. Fora do Orca
          Lite, os hooks não fazem nada.
        </p>

        {loading ? (
          <div className="flex items-center justify-center gap-2 py-6 text-xs text-fg-muted">
            <Loader2 className="h-4 w-4 animate-spin" />
            Verificando integrações...
          </div>
        ) : (
          <div className="space-y-2">
            {integrations.map((agent) => {
              const isBusy = busyAgentId === agent.id;

              return (
                <div
                  key={agent.id}
                  className="flex items-center justify-between gap-3 rounded-lg border border-line-subtle bg-input px-3 py-2.5"
                >
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <span className="text-xs font-semibold text-fg">
                        {agent.name}
                      </span>
                      {agent.installed ? (
                        <span className="inline-flex items-center gap-1 rounded-full bg-emerald-500/15 px-1.5 py-0.5 text-[10px] font-medium text-emerald-500">
                          <Check className="h-2.5 w-2.5" />
                          Instalado
                        </span>
                      ) : agent.detected ? (
                        <span className="rounded-full bg-badge px-1.5 py-0.5 text-[10px] text-fg-muted">
                          Detectado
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
                    className={`inline-flex shrink-0 items-center gap-1.5 rounded-md px-2.5 py-1.5 text-xs font-medium transition disabled:opacity-50 ${
                      agent.installed
                        ? "border border-line bg-surface text-fg-muted hover:border-danger-text/40 hover:bg-danger-soft hover:text-danger-text"
                        : "bg-accent-soft text-accent-text hover:bg-accent-soft-hover"
                    }`}
                  >
                    {isBusy ? (
                      <Loader2 className="h-3 w-3 animate-spin" />
                    ) : agent.installed ? (
                      <Trash2 className="h-3 w-3" />
                    ) : (
                      <Plug className="h-3 w-3" />
                    )}
                    <span>{agent.installed ? "Remover" : "Instalar"}</span>
                  </button>
                </div>
              );
            })}
          </div>
        )}

        <div className="rounded-lg border border-line-subtle bg-surface px-3 py-2.5 text-[11px] leading-relaxed text-fg-muted">
          <div className="font-medium text-fg-secondary">
            Fallback automático ativo
          </div>
          <p className="mt-0.5">
            Outros agentes sem hook configurado continuam funcionando
            automaticamente via sinais nativos do terminal (notificações OSC
            9/777, progresso OSC 9;4, spinner no título e sino).
          </p>
        </div>

        <div className="flex items-center justify-end pt-1">
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg px-3 py-1.5 text-xs font-medium text-fg-muted hover:bg-surface-hover hover:text-fg"
          >
            Fechar
          </button>
        </div>
      </div>
    </Modal>
  );
}

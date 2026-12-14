import { memo, type ReactNode } from "react";
import { Check, Loader2 } from "lucide-react";
import type { AgentStatus, AgentStatusReason } from "../types";

type ActiveAgentStatus = Exclude<AgentStatus, "idle">;

interface AgentStatusBadgeProps {
  status: AgentStatus;
  variant: "tab" | "sidebar";
  hideOnHover?: boolean;
  count?: number;
  reason?: AgentStatusReason;
  agentName?: string;
  message?: string;
}

const REASON_LABELS: Record<AgentStatusReason, string> = {
  permission: "Aguardando permissão",
  question: "Aguardando sua resposta",
  error: "Execução interrompida por erro",
};

const STATUS_CONFIG: Record<
  ActiveAgentStatus,
  {
    defaultTooltip: string;
    tabLabel: string;
    sidebarLabel: string;
    toneClass: string;
    icon: ReactNode;
  }
> = {
  waiting: {
    defaultTooltip: "Aguardando sua resposta",
    tabLabel: "Responder",
    sidebarLabel: "Responder",
    toneClass: "bg-amber-500/15 text-amber-500 ring-amber-500/40",
    icon: (
      <span
        aria-hidden="true"
        className="relative inline-flex h-1.5 w-1.5 shrink-0"
      >
        <span className="absolute inline-flex h-full w-full motion-safe:animate-ping rounded-full bg-amber-400 opacity-75" />
        <span className="relative inline-flex h-1.5 w-1.5 rounded-full bg-amber-500" />
      </span>
    ),
  },
  working: {
    defaultTooltip: "Agente trabalhando",
    tabLabel: "Trabalhando",
    sidebarLabel: "Ativo",
    toneClass: "bg-accent-soft text-accent-text ring-accent-ring",
    icon: (
      <Loader2
        aria-hidden="true"
        className="h-2.5 w-2.5 shrink-0 motion-safe:animate-spin text-accent-icon"
      />
    ),
  },
  done: {
    defaultTooltip: "Trabalho concluído",
    tabLabel: "Pronto",
    sidebarLabel: "Pronto",
    toneClass: "bg-emerald-500/15 text-emerald-500 ring-emerald-500/35",
    icon: <Check aria-hidden="true" className="h-2.5 w-2.5 shrink-0" />,
  },
};

function buildAgentTooltip(
  status: ActiveAgentStatus,
  reason?: AgentStatusReason,
  agentName?: string,
  message?: string,
  count?: number,
): string {
  const prefix = agentName ? `${agentName}: ` : "";
  const detail =
    message ||
    (reason ? REASON_LABELS[reason] : STATUS_CONFIG[status].defaultTooltip);
  const suffix = count && count > 1 ? ` (${count} abas)` : "";
  return `${prefix}${detail}${suffix}`;
}

export const AgentStatusBadge = memo(function AgentStatusBadge({
  status,
  variant,
  hideOnHover = false,
  count,
  reason,
  agentName,
  message,
}: AgentStatusBadgeProps) {
  if (status === "idle") return null;

  const config = STATUS_CONFIG[status];
  const tooltip = buildAgentTooltip(status, reason, agentName, message, count);
  const label = variant === "tab" ? config.tabLabel : config.sidebarLabel;

  return (
    <span
      role="status"
      title={tooltip}
      aria-label={tooltip}
      className={`inline-flex shrink-0 items-center gap-1 rounded-full px-1.5 py-0.5 text-[10px] font-medium leading-none ring-1 ring-inset ${config.toneClass} ${hideOnHover ? "group-hover:hidden" : ""}`}
    >
      {config.icon}
      <span>{label}</span>
      {count && count > 1 && <span className="font-mono">{count}</span>}
    </span>
  );
});

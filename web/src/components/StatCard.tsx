import type { LucideIcon } from "lucide-react";

export function StatCard({
  label,
  value,
  hint,
  icon: Icon,
  accent = "violet",
}: {
  label: string;
  value: string;
  hint?: string;
  icon: LucideIcon;
  accent?: "violet" | "cyan" | "emerald" | "amber";
}) {
  const accents: Record<string, string> = {
    violet: "text-violet-300 bg-violet-500/10 border-violet-400/20",
    cyan: "text-cyan-300 bg-cyan-500/10 border-cyan-400/20",
    emerald: "text-emerald-300 bg-emerald-500/10 border-emerald-400/20",
    amber: "text-amber-300 bg-amber-500/10 border-amber-400/20",
  };

  return (
    <div className="panel panel-hover p-4">
      <div className="flex items-start justify-between">
        <span className="stat-label">{label}</span>
        <span
          className={`flex h-7 w-7 items-center justify-center rounded-lg border ${accents[accent]}`}
        >
          <Icon size={14} />
        </span>
      </div>
      <div className="mt-3 font-mono text-[22px] font-semibold leading-none tabular-nums text-white">
        {value}
      </div>
      {hint && <div className="mt-2 text-[11px] text-white/35">{hint}</div>}
    </div>
  );
}

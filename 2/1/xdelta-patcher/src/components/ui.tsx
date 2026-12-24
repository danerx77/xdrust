import type { ButtonHTMLAttributes, ReactNode } from "react";
import { Loader2 } from "lucide-react";
import { cn } from "@/utils/cn";

export function Card({ className, children }: { className?: string; children: ReactNode }) {
  return (
    <section
      className={cn(
        "rounded-2xl border border-white/10 bg-white/[0.035] shadow-[0_8px_30px_rgba(0,0,0,0.25)] backdrop-blur-sm",
        className
      )}
    >
      {children}
    </section>
  );
}

export function CardHeader({
  step,
  title,
  subtitle,
  right,
}: {
  step?: number | string;
  title: string;
  subtitle?: string;
  right?: ReactNode;
}) {
  return (
    <div className="flex items-start justify-between gap-3 border-b border-white/[0.07] px-5 py-4">
      <div className="flex items-start gap-3">
        {step != null && (
          <span className="mt-0.5 flex h-6 w-6 shrink-0 items-center justify-center rounded-full bg-gradient-to-br from-violet-500 to-cyan-400 text-xs font-bold text-slate-950">
            {step}
          </span>
        )}
        <div>
          <h3 className="text-sm font-semibold tracking-wide text-slate-100">{title}</h3>
          {subtitle && <p className="mt-0.5 text-xs leading-relaxed text-slate-400">{subtitle}</p>}
        </div>
      </div>
      {right}
    </div>
  );
}

type Variant = "primary" | "secondary" | "ghost" | "danger";

export function Button({
  variant = "secondary",
  size = "md",
  loading,
  className,
  children,
  disabled,
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: Variant; size?: "sm" | "md" | "lg"; loading?: boolean }) {
  const styles: Record<Variant, string> = {
    primary:
      "bg-gradient-to-r from-violet-500 to-cyan-500 text-white shadow-lg shadow-violet-900/40 hover:brightness-110 active:brightness-95",
    secondary: "border border-white/12 bg-white/[0.06] text-slate-100 hover:bg-white/[0.11]",
    ghost: "text-slate-300 hover:bg-white/[0.07] hover:text-white",
    danger: "bg-rose-500/90 text-white hover:bg-rose-500",
  };
  const sizes = { sm: "h-8 px-3 text-xs", md: "h-10 px-4 text-sm", lg: "h-12 px-6 text-sm" };
  return (
    <button
      disabled={disabled || loading}
      className={cn(
        "inline-flex items-center justify-center gap-2 rounded-xl font-medium transition disabled:cursor-not-allowed disabled:opacity-45",
        styles[variant],
        sizes[size],
        className
      )}
      {...rest}
    >
      {loading && <Loader2 className="h-4 w-4 animate-spin" />}
      {children}
    </button>
  );
}

const tones = {
  green: "bg-emerald-500/15 text-emerald-300 ring-emerald-400/25",
  sky: "bg-sky-500/15 text-sky-300 ring-sky-400/25",
  amber: "bg-amber-500/15 text-amber-300 ring-amber-400/25",
  red: "bg-rose-500/15 text-rose-300 ring-rose-400/25",
  violet: "bg-violet-500/15 text-violet-300 ring-violet-400/25",
  slate: "bg-slate-500/15 text-slate-300 ring-slate-400/20",
};
export type Tone = keyof typeof tones;

export function Badge({ tone = "slate", children, className }: { tone?: Tone; children: ReactNode; className?: string }) {
  return (
    <span
      className={cn(
        "inline-flex items-center gap-1 whitespace-nowrap rounded-md px-2 py-0.5 text-[11px] font-medium ring-1 ring-inset",
        tones[tone],
        className
      )}
    >
      {children}
    </span>
  );
}

export function Switch({
  checked,
  onChange,
  label,
  hint,
  disabled,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  label: string;
  hint?: string;
  disabled?: boolean;
}) {
  return (
    <label className={cn("flex cursor-pointer items-start gap-3", disabled && "pointer-events-none opacity-50")}>
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        onClick={() => onChange(!checked)}
        className={cn(
          "relative mt-0.5 h-5 w-9 shrink-0 rounded-full transition",
          checked ? "bg-gradient-to-r from-violet-500 to-cyan-500" : "bg-white/15"
        )}
      >
        <span
          className={cn("absolute top-0.5 h-4 w-4 rounded-full bg-white shadow transition-all", checked ? "left-[18px]" : "left-0.5")}
        />
      </button>
      <span>
        <span className="block text-sm text-slate-200">{label}</span>
        {hint && <span className="block text-xs leading-relaxed text-slate-500">{hint}</span>}
      </span>
    </label>
  );
}

/** Zwykłe pole wyboru (checkbox) z opisem – do opcji, które mają być wyraźnie widoczne. */
export function Checkbox({
  checked,
  onChange,
  label,
  hint,
  disabled,
  badge,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  label: ReactNode;
  hint?: ReactNode;
  disabled?: boolean;
  badge?: ReactNode;
}) {
  return (
    <label
      className={cn(
        "flex cursor-pointer items-start gap-3 rounded-xl border px-3.5 py-3 transition",
        checked ? "border-violet-400/40 bg-violet-500/[0.08]" : "border-white/10 bg-black/20 hover:border-white/20",
        disabled && "pointer-events-none opacity-50"
      )}
    >
      <input
        type="checkbox"
        checked={checked}
        disabled={disabled}
        onChange={(e) => onChange(e.target.checked)}
        className="mt-0.5 h-4 w-4 shrink-0 accent-violet-500"
      />
      <span className="min-w-0 flex-1">
        <span className="flex flex-wrap items-center gap-2 text-sm font-medium text-slate-100">
          {label}
          {badge}
        </span>
        {hint && <span className="mt-0.5 block text-xs leading-relaxed text-slate-400">{hint}</span>}
      </span>
    </label>
  );
}

export function ProgressBar({ value, className }: { value: number; className?: string }) {
  const pct = Math.max(0, Math.min(1, value)) * 100;
  return (
    <div className={cn("h-2 w-full overflow-hidden rounded-full bg-white/10", className)}>
      <div
        className="h-full rounded-full bg-gradient-to-r from-violet-500 via-indigo-400 to-cyan-400 transition-[width] duration-150"
        style={{ width: `${pct}%` }}
      />
    </div>
  );
}

export function Stat({ label, value, tone = "slate" }: { label: string; value: ReactNode; tone?: Tone }) {
  const color: Record<Tone, string> = {
    green: "text-emerald-300",
    sky: "text-sky-300",
    amber: "text-amber-300",
    red: "text-rose-300",
    violet: "text-violet-300",
    slate: "text-slate-100",
  };
  return (
    <div className="rounded-xl border border-white/[0.08] bg-black/20 px-3 py-2.5">
      <div className={cn("text-xl font-semibold tabular-nums", color[tone])}>{value}</div>
      <div className="text-[11px] uppercase tracking-wider text-slate-500">{label}</div>
    </div>
  );
}

export function Select<T extends string | number>({
  value,
  onChange,
  options,
  className,
}: {
  value: T;
  onChange: (v: T) => void;
  options: { value: T; label: string }[];
  className?: string;
}) {
  return (
    <select
      value={value}
      onChange={(e) => {
        const raw = e.target.value;
        const found = options.find((o) => String(o.value) === raw);
        if (found) onChange(found.value);
      }}
      className={cn(
        "h-9 rounded-lg border border-white/10 bg-slate-900 px-2.5 text-sm text-slate-100 outline-none focus:border-violet-400/60",
        className
      )}
    >
      {options.map((o) => (
        <option key={String(o.value)} value={o.value}>
          {o.label}
        </option>
      ))}
    </select>
  );
}

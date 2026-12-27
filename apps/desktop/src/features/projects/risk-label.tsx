import { cn } from "cn";
import { CircleCheck, Eye, Lock } from "lucide-react";
import type { Risk } from "@/bindings";

const RISKS = {
  low: { name: "Low risk", Icon: CircleCheck },
  review: { name: "Needs a look", Icon: Eye },
  protected: { name: "Protected", Icon: Lock },
} satisfies Record<Risk, unknown>;

/** What removing something could cost, in words. The icon only repeats it. */
export function RiskLabel({ risk, className }: { risk: Risk; className?: string }) {
  const { name, Icon } = RISKS[risk];
  return (
    <span
      className={cn(
        "inline-flex items-center gap-1 rounded-full px-2 py-1 text-xs font-semibold whitespace-nowrap",
        {
          low: "bg-secondary text-secondary-foreground",
          review: "bg-amber-500/10 text-amber-900 dark:text-amber-200",
          protected: "bg-destructive/10 text-destructive",
        }[risk],
        className,
      )}
    >
      <Icon aria-hidden className="size-3.5 shrink-0" />
      {name}
    </span>
  );
}

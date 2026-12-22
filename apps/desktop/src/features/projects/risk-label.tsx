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
    <span className={cn("inline-flex items-center gap-1.5 whitespace-nowrap", className)}>
      <Icon aria-hidden className="size-4 shrink-0 text-muted-foreground" />
      {name}
    </span>
  );
}

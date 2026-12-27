import { cn } from "cn";
import { CircleAlert } from "lucide-react";
import type { ReactNode } from "react";

/** Something that went wrong or is missing. Give it `role="alert"` when it has just happened. */
export function Notice({
  role,
  className,
  children,
}: {
  role?: "alert";
  className?: string;
  children: ReactNode;
}) {
  return (
    <div role={role} className={cn("flex gap-3 rounded-xl bg-destructive/5 p-4", className)}>
      <CircleAlert aria-hidden className="mt-0.5 size-5 shrink-0 text-destructive" />
      <div className="max-w-prose min-w-0 wrap-anywhere">{children}</div>
    </div>
  );
}

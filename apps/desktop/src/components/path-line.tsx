import { cn } from "cn";
import { Name } from "@/components/name";

/** A path on one line. It is cut at the start, because the end says where it leads. */
export function PathLine({
  path,
  id,
  className,
}: {
  path: string;
  id?: string;
  className?: string;
}) {
  return (
    <p id={id} dir="rtl" title={path} className={cn("truncate text-left font-path", className)}>
      <Name dir="ltr" text={path} />
    </p>
  );
}

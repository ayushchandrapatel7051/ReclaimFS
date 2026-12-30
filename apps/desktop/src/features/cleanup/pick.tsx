import type { Choice, Finding } from "@/bindings";
import { Checkbox } from "@/components/ui/checkbox";
import { useSelection } from "./selection";

/** What is protected cannot be picked. The history of a repository is never offered. */
export function canPick({ risk, group }: Finding): boolean {
  return risk !== "protected" && group !== "history";
}

export function choiceOf({ id }: Finding): Choice {
  return { type: "finding", id };
}

/** What may be picked together. What needs a look first is picked one by one. */
export function lowRiskOf(findings: readonly Finding[]): Choice[] {
  return findings.filter((finding) => finding.risk === "low" && canPick(finding)).map(choiceOf);
}

type PickBoxProps = Omit<
  React.ComponentProps<typeof Checkbox>,
  "checked" | "onCheckedChange" | "value"
> & { choices: readonly Choice[] };

/** A checkbox for one choice, or for several with a mixed state when only some of them are picked. */
export function PickBox({ choices, ...props }: PickBoxProps) {
  const { has, set, readOnly } = useSelection();
  if (readOnly) return null;
  const picked = choices.filter(has).length;
  return (
    <Checkbox
      {...props}
      checked={picked === choices.length ? true : picked > 0 ? "indeterminate" : false}
      onCheckedChange={(checked) => {
        set(choices, checked === true);
      }}
    />
  );
}

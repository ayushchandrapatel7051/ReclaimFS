import { CircleAlert } from "lucide-react";

export function PickError({ message }: { message: string }) {
  return (
    <div role="alert" className="mt-4 flex gap-3">
      <CircleAlert aria-hidden className="mt-0.5 size-5 shrink-0 text-destructive" />
      <div className="max-w-prose">
        <p className="font-semibold">The folder could not be chosen.</p>
        <p className="wrap-anywhere text-muted-foreground">The system reported: {message}</p>
      </div>
    </div>
  );
}

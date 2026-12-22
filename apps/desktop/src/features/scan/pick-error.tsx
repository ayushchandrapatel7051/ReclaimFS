import { Notice } from "@/components/notice";

export function PickError({ message }: { message: string }) {
  return (
    <Notice role="alert" className="mt-4">
      <p className="font-semibold">The folder could not be chosen.</p>
      <p className="text-muted-foreground">The system reported: {message}</p>
    </Notice>
  );
}

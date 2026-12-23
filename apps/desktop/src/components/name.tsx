import { visible } from "@/lib/format";

/** A file name or a path. It cannot change the direction of the text around it, nor hide what it is. */
export function Name({ text, dir }: { text: string; dir?: "ltr" }) {
  return <bdi dir={dir}>{visible(text)}</bdi>;
}

import { ChevronDown, FolderOpen } from "lucide-react";
import { useCallback, useState } from "react";
import type { LargeFile, LargeFiles } from "@/bindings";
import { Failure } from "@/components/failure";
import { PathLine } from "@/components/path-line";
import { Button } from "@/components/ui/button";
import type { Location } from "@/features/explore/location";
import { formatBytes, formatCount, formatDate, formatQuantity, lastPart } from "@/lib/format";
import { useAnswer } from "@/lib/use-answer";
import { listLargeFiles } from "./large-files";

const MIB = 1024 ** 2;
const SMALLEST_SIZES = [10, 100, 500, 1024, 5 * 1024].map((mebibytes) => mebibytes * MIB);
const LIMIT = 500;

export interface LargeFilesViewProps {
  scanId: number;
  /** Shows a file in its folder. */
  onShow: (location: Location) => void;
}

/** The largest files of a scan, wherever they are. */
export function LargeFilesView({ scanId, onShow }: LargeFilesViewProps) {
  const [minBytes, setMinBytes] = useState(100 * MIB);
  const ask = useCallback(
    async () => ({ minBytes, found: await listLargeFiles(scanId, minBytes, LIMIT) }),
    [scanId, minBytes],
  );
  const { value, error, loading, retry } = useAnswer(ask);

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <label className="flex items-center gap-2 text-sm">
        <span className="text-muted-foreground">Smallest size</span>
        {/* The look of WebKitGTK ignores the colours of the page. */}
        <span className="relative">
          <select
            value={minBytes}
            onChange={(event) => {
              setMinBytes(Number(event.target.value));
            }}
            className="h-8 appearance-none rounded-md border border-input bg-popover pr-8 pl-2.5 text-popover-foreground focus-visible:outline-2"
          >
            {SMALLEST_SIZES.map((bytes) => (
              <option key={bytes} value={bytes}>
                {sizeChoice(bytes)}
              </option>
            ))}
          </select>
          <ChevronDown
            aria-hidden
            className="pointer-events-none absolute top-2 right-2 size-4 text-muted-foreground"
          />
        </span>
      </label>

      {error ? (
        <Failure
          error={error}
          what="The files could not be listed."
          onRetry={retry}
          className="mt-4"
        />
      ) : value ? (
        <div
          aria-busy={loading}
          className="flex min-h-0 flex-1 flex-col transition-opacity delay-150 aria-busy:opacity-60"
        >
          <p role="status" className="mt-2">
            {summary(value.found, value.minBytes)}
          </p>
          {value.found.files.length > 0 && <FileTable files={value.found.files} onShow={onShow} />}
        </div>
      ) : (
        <p className="mt-2 text-muted-foreground">Looking for large files…</p>
      )}
    </div>
  );
}

/** Whole numbers, such as `5 GiB`: these are limits to choose from, not measurements. */
function sizeChoice(bytes: number): string {
  return formatBytes(bytes).replace(".0 ", " ");
}

function summary({ count, allocatedBytes, files }: LargeFiles, minBytes: number): string {
  const size = sizeChoice(minBytes);
  if (count === 0) return `No file uses ${size} or more.`;
  const all = `${formatQuantity(count, "file")} ${count === 1 ? "uses" : "use"} ${size} or more, ${formatBytes(allocatedBytes)} in total.`;
  const rest = count - files.length;
  if (rest === 0) return all;
  return `${all} The largest ${formatCount(files.length)} are listed, ${formatCount(rest)} are not.`;
}

function FileTable({ files, onShow }: { files: LargeFile[]; onShow: (to: Location) => void }) {
  return (
    // WebKitGTK lays the scroll bar over the content, where it would take the clicks on the buttons.
    // So it goes into the margin of the page.
    <div className="relative mt-2 -mr-4 min-h-0 flex-1 overflow-y-auto pr-5.5 sm:-mr-6 sm:pr-6">
      <table aria-label="Large files" className="w-full table-fixed text-sm">
        <thead className="sticky top-0 bg-background text-left text-muted-foreground">
          <tr className="border-b">
            <th scope="col" className="py-1.5 pr-3 font-medium">
              Name
            </th>
            <th scope="col" className="hidden w-2/5 py-1.5 pr-3 font-medium md:table-cell">
              Folder
            </th>
            <th scope="col" className="w-24 py-1.5 pr-3 text-right font-medium">
              Size
            </th>
            <th
              scope="col"
              className="hidden w-28 py-1.5 pr-3 text-right font-medium sm:table-cell"
            >
              Changed
            </th>
            <th scope="col" className="w-10">
              <span className="sr-only">Show in folder</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {files.map((file) => (
            <Row key={file.id} file={file} onShow={onShow} />
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Row({ file, onShow }: { file: LargeFile; onShow: (to: Location) => void }) {
  const name = lastPart(file.path);
  const folder = file.path.slice(0, -name.length - 1) || "/";

  return (
    <tr className="border-b last:border-b-0 hover:bg-muted">
      <td className="py-1.5 pr-3">
        <p title={name} className="truncate font-semibold">
          {name}
        </p>
        <PathLine path={folder} className="text-muted-foreground md:hidden" />
        <p className="text-muted-foreground sm:hidden">Changed {formatDate(file.modified)}</p>
        {file.hardLinked && (
          <p className="text-muted-foreground">
            Also has other names. Removing only this one frees nothing.
          </p>
        )}
      </td>
      <td className="hidden py-1.5 pr-3 md:table-cell">
        <PathLine path={folder} className="text-muted-foreground" />
      </td>
      <td className="py-1.5 pr-3 text-right whitespace-nowrap tabular-nums">
        {formatBytes(file.allocatedBytes)}
      </td>
      <td className="hidden py-1.5 pr-3 text-right whitespace-nowrap tabular-nums sm:table-cell">
        {formatDate(file.modified)}
      </td>
      <td className="py-1.5 text-right">
        <Button
          variant="ghost"
          size="icon-sm"
          aria-label={`Show ${name} in its folder`}
          title="Show in folder"
          onClick={() => {
            onShow({ directory: file.directory, selected: { id: file.id, child: file.id } });
          }}
        >
          <FolderOpen aria-hidden />
        </Button>
      </td>
    </tr>
  );
}

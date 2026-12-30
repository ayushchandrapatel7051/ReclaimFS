import { useEffect, useState } from "react";
import type { Drive } from "@/bindings";
import { toCommandError } from "@/lib/command-error";
import { listVolumes } from "./volume";

interface Reading {
  volumes: Drive[];
  takenAt: Date;
}

interface VolumesState {
  /** The last successful reading. It stays while a refresh runs and after a refresh fails. */
  reading: Reading | null;
  error: string | null;
  loading: boolean;
}

/** Reads the volumes. A failure is returned, never thrown. */
async function read(): Promise<{ reading: Reading; error: null } | { error: string }> {
  try {
    const volumes = await listVolumes();
    return { reading: { volumes, takenAt: new Date() }, error: null };
  } catch (error) {
    return { error: toCommandError(error).message };
  }
}

export function useVolumes(page: "overview" | "drives" | null) {
  const [state, setState] = useState<VolumesState>({ reading: null, error: null, loading: true });

  const [request, setRequest] = useState(0);

  useEffect(() => {
    if (!page) return;
    let active = true;
    void read().then((result) => {
      if (active) setState((previous) => ({ ...previous, ...result, loading: false }));
    });
    return () => {
      active = false;
    };
  }, [page, request]);

  function refresh() {
    if (state.loading) return;
    setState((previous) => ({ ...previous, loading: true }));
    setRequest((previous) => previous + 1);
  }

  return { ...state, refresh };
}

import { useEffect, useState } from "react";
import { listVolumes, type Volume } from "./volume";

interface Reading {
  volumes: Volume[];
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
    // Tauri rejects with the string that the Rust command returned.
    return { error: error instanceof Error ? error.message : String(error) };
  }
}

export function useVolumes() {
  const [state, setState] = useState<VolumesState>({ reading: null, error: null, loading: true });

  useEffect(() => {
    void read().then((result) => {
      setState((previous) => ({ ...previous, ...result, loading: false }));
    });
  }, []);

  function refresh() {
    if (state.loading) return;
    setState((previous) => ({ ...previous, loading: true }));
    void read().then((result) => {
      setState((previous) => ({ ...previous, ...result, loading: false }));
    });
  }

  return { ...state, refresh };
}

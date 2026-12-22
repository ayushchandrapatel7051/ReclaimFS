import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useSurface } from "./use-surface";

afterEach(() => {
  delete document.documentElement.dataset.appearance;
  vi.unstubAllGlobals();
});

it("asks for another drawing when the appearance changes", async () => {
  const { result } = renderHook(() => useSurface());
  const element = document.createElement("div");
  Object.defineProperty(element, "clientWidth", { value: 300 });
  act(() => {
    result.current[0](element);
  });
  expect(result.current[1].width).toBe(300);
  const before = result.current[1].look;

  document.documentElement.dataset.appearance = "dark";
  await waitFor(() => {
    expect(result.current[1].look).toBeGreaterThan(before);
  });
});

it("asks for another drawing when the system changes its appearance", () => {
  const queries = new Map<string, EventTarget>();
  vi.stubGlobal("matchMedia", (query: string) => {
    const target = queries.get(query) ?? new EventTarget();
    queries.set(query, target);
    return target;
  });
  const { result } = renderHook(() => useSurface());
  act(() => {
    result.current[0](document.createElement("div"));
  });
  act(() => {
    queries.get("(prefers-color-scheme: dark)")?.dispatchEvent(new Event("change"));
  });
  expect(result.current[1].look).toBe(1);
});

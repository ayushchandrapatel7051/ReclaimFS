import { describe, expect, it } from "vitest";
import {
  MAX_HEIGHT,
  offsetToShow,
  ROW_HEIGHT,
  rowsInView,
  rowsPerPage,
  scrollHeight,
  toOffset,
  toScrollTop,
} from "./virtual";

const viewport = 10 * ROW_HEIGHT;
const small = { total: 1000, viewport };
/** Twice as tall as an element may be. */
const huge = { total: (2 * MAX_HEIGHT) / ROW_HEIGHT, viewport };

describe("rowsInView", () => {
  it("draws the rows in view and a few beyond each edge", () => {
    expect(rowsInView(100 * ROW_HEIGHT, small)).toEqual({ first: 92, end: 118 });
  });

  it("stays inside the list", () => {
    expect(rowsInView(0, small)).toEqual({ first: 0, end: 18 });
    expect(rowsInView(990 * ROW_HEIGHT, small)).toEqual({ first: 982, end: 1000 });
    expect(rowsInView(0, { total: 0, viewport })).toEqual({ first: 0, end: 0 });
    // The position of a longer list, before it is set back.
    expect(rowsInView(500 * ROW_HEIGHT, { total: 3, viewport })).toEqual({ first: 3, end: 3 });
  });
});

describe("offsetToShow", () => {
  it("moves as little as it can", () => {
    const offset = 100 * ROW_HEIGHT;
    expect(offsetToShow(105, offset, small)).toBe(offset);
    expect(offsetToShow(99, offset, small)).toBe(99 * ROW_HEIGHT);
    expect(offsetToShow(110, offset, small)).toBe(101 * ROW_HEIGHT);
  });

  it("does not move a list that fits", () => {
    expect(offsetToShow(2, 0, { total: 3, viewport })).toBe(0);
  });
});

describe("a list that an element cannot hold", () => {
  it("is as tall as the limit", () => {
    expect(scrollHeight(small.total)).toBe(1000 * ROW_HEIGHT);
    expect(scrollHeight(huge.total)).toBe(MAX_HEIGHT);
  });

  it("reaches its first and last row with the scroll bar", () => {
    expect(toOffset(0, huge)).toBe(0);
    expect(toOffset(MAX_HEIGHT - viewport, huge)).toBeCloseTo(huge.total * ROW_HEIGHT - viewport);
    expect(rowsInView(toOffset(MAX_HEIGHT - viewport, huge), huge).end).toBe(huge.total);
  });

  it("turns a position into a scroll position and back", () => {
    const offset = 500_000 * ROW_HEIGHT;
    expect(toOffset(toScrollTop(offset, huge), huge)).toBeCloseTo(offset);
    expect(toScrollTop(offset, small)).toBe(offset);
  });
});

it("keeps one row in view when a page goes down", () => {
  expect(rowsPerPage(viewport)).toBe(9);
  expect(rowsPerPage(ROW_HEIGHT)).toBe(1);
});

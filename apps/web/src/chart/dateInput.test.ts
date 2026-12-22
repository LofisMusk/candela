import { describe, expect, it } from "vitest";
import { formatDateTime, parseDate, parseDateTime, parseTime } from "./dateInput";

describe("go to date input", () => {
  it("reads day-first and ISO dates", () => {
    for (const s of ["5.09.2020", "05.09.2020", "5/9/2020", " 5 9 2020 ", "2020-09-05"])
      expect(parseDate(s)).toBe("2020-09-05");
  });

  it("refuses dates that do not exist", () => {
    for (const s of ["31.02.2020", "13.13.2020", "2020", "", "5.9.20"])
      expect(parseDate(s)).toBeUndefined();
    expect(parseDate("29.02.2020")).toBe("2020-02-29");
  });

  it("reads times, midnight when empty", () => {
    expect(parseTime("")).toBe(0);
    expect(parseTime("9")).toBe(540);
    expect(parseTime("14:30")).toBe(870);
    expect(parseTime("1430")).toBe(870);
    expect(parseTime("24:00")).toBeUndefined();
    expect(parseTime("12:60")).toBeUndefined();
  });

  it("combines both in UTC and formats them back", () => {
    const t = Date.UTC(2020, 8, 5, 14, 30);
    expect(parseDateTime("5.09.2020", "14:30")).toBe(t);
    expect(formatDateTime(t)).toEqual({ date: "05.09.2020", time: "14:30" });
    expect(parseDateTime("5.09.2020", "x")).toBeUndefined();
  });
});

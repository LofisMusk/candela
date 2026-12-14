import { describe, expect, it } from "vitest";
import { parseStoredServer } from "./server";

describe("parseStoredServer", () => {
  it("reads a stored choice, including the same origin", () => {
    expect(parseStoredServer('{"version":1,"url":"https://c.example"}')).toBe(
      "https://c.example",
    );
    expect(parseStoredServer('{"version":1,"url":""}')).toBe("");
  });

  it("ignores nothing, garbage and invalid URLs", () => {
    expect(parseStoredServer(null)).toBeNull();
    expect(parseStoredServer("{oops")).toBeNull();
    expect(parseStoredServer('{"url":5}')).toBeNull();
    expect(parseStoredServer('{"url":"http://insecure.example"}')).toBeNull();
  });
});

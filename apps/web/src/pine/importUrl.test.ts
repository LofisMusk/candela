import { describe, expect, it, vi } from "vitest";
import { ImportError, fetchScript, pickGistFile, resolveScriptUrl } from "./importUrl";

describe("resolveScriptUrl", () => {
  it("turns GitHub file links into raw links", () => {
    expect(
      resolveScriptUrl("https://github.com/me/pine/blob/main/src/My%20RSI.pine"),
    ).toEqual({
      kind: "raw",
      url: "https://raw.githubusercontent.com/me/pine/main/src/My%20RSI.pine",
      name: "My RSI",
    });
    expect(resolveScriptUrl("https://github.com/me/pine/raw/v1/a.pine")).toMatchObject({
      url: "https://raw.githubusercontent.com/me/pine/v1/a.pine",
    });
  });

  it("uses the Gist API, keeping the file anchor", () => {
    expect(resolveScriptUrl("https://gist.github.com/me/0123abcd")).toEqual({
      kind: "gist",
      api: "https://api.github.com/gists/0123abcd",
    });
    expect(resolveScriptUrl("https://gist.github.com/0123abcd#file-ema-pine")).toEqual({
      kind: "gist",
      api: "https://api.github.com/gists/0123abcd",
      file: "ema-pine",
    });
  });

  it("passes raw links through", () => {
    expect(
      resolveScriptUrl("https://raw.githubusercontent.com/me/r/main/x.pine"),
    ).toMatchObject({ kind: "raw", name: "x" });
    expect(resolveScriptUrl("https://example.org/scripts/vol.txt")).toMatchObject({
      kind: "raw",
      name: "vol",
    });
  });

  it("refuses tradingview.com, http and junk", () => {
    expect(() => resolveScriptUrl("https://www.tradingview.com/script/abc/")).toThrow(
      /tradingview\.com/,
    );
    expect(() => resolveScriptUrl("https://tradingview.com/x")).toThrow(ImportError);
    expect(() => resolveScriptUrl("http://example.org/a.pine")).toThrow(/https/);
    expect(() => resolveScriptUrl("not a url")).toThrow(/full link/);
    expect(() => resolveScriptUrl("https://github.com/me/repo")).toThrow(/file/);
  });
});

describe("pickGistFile", () => {
  const files = [{ filename: "README.md" }, { filename: "My EMA.pine" }];
  it("prefers the anchored file, then the first .pine file", () => {
    expect(pickGistFile(files, "readme-md")?.filename).toBe("README.md");
    expect(pickGistFile(files)?.filename).toBe("My EMA.pine");
    expect(pickGistFile([{ filename: "a.txt" }])?.filename).toBe("a.txt");
  });
});

const response = (body: string, status = 200) =>
  new Response(body, { status, headers: { "content-type": "text/plain" } });

describe("fetchScript", () => {
  it("downloads a raw file without credentials", async () => {
    const f = vi.fn(async () => response("//@version=6\nindicator('x')"));
    const s = await fetchScript("https://github.com/a/b/blob/main/x.pine", f);
    expect(s).toEqual({ name: "x", source: "//@version=6\nindicator('x')" });
    expect(f).toHaveBeenCalledWith(
      "https://raw.githubusercontent.com/a/b/main/x.pine",
      expect.objectContaining({ credentials: "omit" }),
    );
  });

  it("reads a Gist through the API and follows truncated files", async () => {
    const f = vi.fn(async (url: string | URL | Request) =>
      String(url).startsWith("https://api.github.com")
        ? response(
            JSON.stringify({
              files: {
                "s.pine": {
                  filename: "s.pine",
                  content: "partial",
                  truncated: true,
                  raw_url: "https://gist.githubusercontent.com/raw/s.pine",
                },
              },
            }),
          )
        : response("full source"),
    );
    expect(await fetchScript("https://gist.github.com/u/abc123", f)).toEqual({
      name: "s",
      source: "full source",
    });
  });

  it("explains failures", async () => {
    await expect(
      fetchScript("https://example.org/a.pine", async () => response("", 404)),
    ).rejects.toThrow(/Not found/);
    await expect(
      fetchScript("https://example.org/a.pine", async () =>
        response("<!DOCTYPE html><html></html>"),
      ),
    ).rejects.toThrow(/web page/);
    await expect(
      fetchScript("https://example.org/a.pine", async () => {
        throw new TypeError("Failed to fetch");
      }),
    ).rejects.toThrow(/network or CORS/);
  });
});

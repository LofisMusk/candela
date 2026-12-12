import { describe, expect, it } from "vitest";
import { renderMarkdown as md } from "./markdown";

describe("renderMarkdown", () => {
  it("escapes HTML everywhere", () => {
    expect(md("<script>alert(1)</script>")).toBe(
      "<p>&lt;script&gt;alert(1)&lt;/script&gt;</p>",
    );
    expect(md("# <img src=x onerror=alert(1)>")).toBe(
      "<h3>&lt;img src=x onerror=alert(1)&gt;</h3>",
    );
    expect(md("```\n<b>x</b>\n```")).toBe("<pre><code>&lt;b&gt;x&lt;/b&gt;</code></pre>");
    expect(md("- <i>a</i>")).toBe("<ul><li>&lt;i&gt;a&lt;/i&gt;</li></ul>");
  });

  it("only links http, https and mailto", () => {
    expect(md("[x](javascript:alert(1))")).toBe("<p>[x](javascript:alert(1))</p>");
    expect(md("[docs](https://example.com/a?b=1&c=2)")).toBe(
      '<p><a href="https://example.com/a?b=1&amp;c=2" target="_blank" rel="noopener noreferrer">docs</a></p>',
    );
    // a quote cannot break out of the attribute (it is escaped first)
    expect(md('[x](https://e.com/"onmouseover="a)')).not.toContain('"onmouseover');
  });

  it("renders the supported subset", () => {
    expect(md("## Plan\nBuy the **retest**, *not* the `breakout`.\nSecond line")).toBe(
      "<h4>Plan</h4><p>Buy the <strong>retest</strong>, <em>not</em> the <code>breakout</code>.<br>Second line</p>",
    );
    expect(md("1. one\n2. two\n\n- a\n- b")).toBe(
      "<ol><li>one</li><li>two</li></ol><ul><li>a</li><li>b</li></ul>",
    );
    expect(md("> calm\n> down\n\n---")).toBe(
      "<blockquote><p>calm<br>down</p></blockquote><hr>",
    );
    expect(md("snake_case_name stays")).toBe("<p>snake_case_name stays</p>");
    expect(md("`**not bold**`")).toBe("<p><code>**not bold**</code></p>");
    expect(md("")).toBe("");
  });
});

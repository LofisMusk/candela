import { describe, expect, it } from "vitest";
import type { ChannelReport, NotificationSettings } from "../api/types";
import { describeDevice, reportLine, reportTone, withChannel } from "./model";

const r = (over: Partial<ChannelReport>): ChannelReport => ({
  channel: "web_push",
  status: "sent",
  delivered: 0,
  failed: 0,
  removed: 0,
  ...over,
});

describe("reportLine", () => {
  it("describes each status", () => {
    expect(reportLine(r({ status: "sent", delivered: 1 }))).toBe(
      "Web Push: sent to 1 device",
    );
    expect(reportLine(r({ channel: "ntfy", status: "sent", delivered: 1 }))).toBe(
      "ntfy: sent to your topic",
    );
    expect(
      reportLine(
        r({
          status: "partial",
          delivered: 1,
          failed: 1,
          removed: 1,
          error: "the service answered 400",
        }),
      ),
    ).toBe("Web Push: sent to 1 device, 1 failed (1 removed): the service answered 400");
    expect(
      reportLine(r({ channel: "email", status: "failed", error: "smtp down" })),
    ).toBe("Email: failed: smtp down");
    expect(
      reportLine(r({ channel: "unified_push", status: "skipped", reason: "no_target" })),
    ).toBe("UnifiedPush: skipped (nowhere to send)");
    expect(
      reportLine(r({ channel: "email", status: "skipped", reason: "disabled" })),
    ).toBe("Email: skipped (turned off)");
  });

  it("gives a tone", () => {
    expect(reportTone(r({ status: "sent" }))).toBe("ok");
    expect(reportTone(r({ status: "partial" }))).toBe("error");
    expect(reportTone(r({ status: "skipped" }))).toBe("muted");
  });
});

describe("describeDevice", () => {
  it("uses the label, else the kind", () => {
    expect(
      describeDevice({
        id: "1",
        kind: "web_push",
        label: "Firefox on Linux",
        push_service: "https://updates.push.services.mozilla.com",
        created_at: 0,
      }),
    ).toEqual({
      title: "Firefox on Linux",
      detail: "Web Push · updates.push.services.mozilla.com",
    });
    expect(
      describeDevice({
        id: "2",
        kind: "unified_push",
        label: " ",
        push_service: "https://ntfy.example.com",
        created_at: 0,
      }).title,
    ).toBe("UnifiedPush");
  });
});

describe("withChannel", () => {
  it("switches one channel and keeps the rest", () => {
    const s: NotificationSettings = {
      ntfy: { enabled: true, available: true, topic: "t" },
      web_push: { enabled: true, available: true, subscriptions: 1 },
      unified_push: { enabled: true, available: true, subscriptions: 0 },
      email: { enabled: false, available: true, address: "a@b.c" },
    };
    const next = withChannel(s, "email", true);
    expect(next.email).toEqual({ enabled: true, available: true, address: "a@b.c" });
    expect(next.ntfy).toBe(s.ntfy);
    expect(s.email.enabled).toBe(false);
  });
});

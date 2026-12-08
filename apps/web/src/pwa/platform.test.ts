import { describe, expect, it } from "vitest";
import {
  isIos,
  isIosSafari,
  isStandalone,
  shouldShowIosHint,
  type PlatformInfo,
} from "./platform";

const IPHONE_SAFARI =
  "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
const IPHONE_CHROME =
  "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/131.0.6778.73 Mobile/15E148 Safari/604.1";
const IPHONE_WEBVIEW =
  "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148";
const IPAD_DESKTOP_MODE =
  "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";
const ANDROID_CHROME =
  "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36";

const p = (over: Partial<PlatformInfo>): PlatformInfo => ({
  userAgent: IPHONE_SAFARI,
  platform: "iPhone",
  maxTouchPoints: 5,
  iosStandalone: false,
  displayStandalone: false,
  ...over,
});

describe("iOS detection", () => {
  it("recognises iPhone and iPadOS (which reports a Mac with touch)", () => {
    expect(isIos(p({}))).toBe(true);
    expect(isIos(p({ userAgent: IPAD_DESKTOP_MODE, platform: "MacIntel" }))).toBe(true);
    expect(
      isIos(p({ userAgent: IPAD_DESKTOP_MODE, platform: "MacIntel", maxTouchPoints: 0 })),
    ).toBe(false);
    expect(isIos(p({ userAgent: ANDROID_CHROME, platform: "Linux armv8l" }))).toBe(false);
  });

  it("never treats an Android user agent as iOS, even on a Mac platform with touch", () => {
    // what Chrome device emulation reports on a Mac
    const emulated = p({
      userAgent: ANDROID_CHROME,
      platform: "MacIntel",
      maxTouchPoints: 5,
    });
    expect(isIos(emulated)).toBe(false);
    expect(shouldShowIosHint(emulated, false)).toBe(false);
  });

  it("tells Safari from other iOS browsers and web views", () => {
    expect(isIosSafari(p({}))).toBe(true);
    expect(isIosSafari(p({ userAgent: IPHONE_CHROME }))).toBe(false);
    expect(isIosSafari(p({ userAgent: IPHONE_WEBVIEW }))).toBe(false);
  });
});

describe("standalone", () => {
  it("uses navigator.standalone or the display mode", () => {
    expect(isStandalone(p({}))).toBe(false);
    expect(isStandalone(p({ iosStandalone: true }))).toBe(true);
    expect(isStandalone(p({ iosStandalone: undefined, displayStandalone: true }))).toBe(
      true,
    );
  });
});

describe("shouldShowIosHint", () => {
  it("shows in iOS Safari until dismissed", () => {
    expect(shouldShowIosHint(p({}), false)).toBe(true);
    expect(shouldShowIosHint(p({}), true)).toBe(false);
  });

  it("never shows inside the installed app", () => {
    expect(shouldShowIosHint(p({ iosStandalone: true }), false)).toBe(false);
    expect(shouldShowIosHint(p({ displayStandalone: true }), false)).toBe(false);
  });

  it("does not show where the install prompt exists or Safari is absent", () => {
    expect(
      shouldShowIosHint(p({ userAgent: ANDROID_CHROME, platform: "Linux" }), false),
    ).toBe(false);
    expect(shouldShowIosHint(p({ userAgent: IPHONE_CHROME }), false)).toBe(false);
  });
});

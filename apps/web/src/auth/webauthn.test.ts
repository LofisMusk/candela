import { afterEach, describe, expect, it, vi } from "vitest";
import {
  ceremonyFailure,
  creationOptions,
  credentialToJson,
  fromBase64Url,
  requestOptions,
  suggestPasskeyName,
  toBase64Url,
  withoutNulls,
} from "./webauthn";

const bytes = (...b: number[]) => new Uint8Array(b);

describe("base64url", () => {
  it("encodes without padding and with the URL alphabet", () => {
    expect(toBase64Url(bytes())).toBe("");
    expect(toBase64Url(bytes(0xfb, 0xff))).toBe("-_8");
    expect(toBase64Url(bytes(1, 2, 3, 4))).toBe("AQIDBA");
    expect(toBase64Url(bytes(1, 2, 3, 4).buffer)).toBe("AQIDBA");
  });

  it("encodes only the view's window of a larger buffer", () => {
    const buf = bytes(9, 1, 2, 3, 9);
    expect(toBase64Url(new Uint8Array(buf.buffer, 1, 3))).toBe("AQID");
  });

  it("decodes base64url, padded and standard base64", () => {
    expect([...fromBase64Url("-_8")]).toEqual([0xfb, 0xff]);
    expect([...fromBase64Url("+/8=")]).toEqual([0xfb, 0xff]);
    expect([...fromBase64Url("AQIDBA")]).toEqual([1, 2, 3, 4]);
    expect([...fromBase64Url("")]).toEqual([]);
  });

  it("round-trips every byte value", () => {
    const all = new Uint8Array(256).map((_, i) => i);
    expect([...fromBase64Url(toBase64Url(all))]).toEqual([...all]);
  });

  it("rejects text that is not base64", () => {
    expect(() => fromBase64Url("a b")).toThrow(TypeError);
    expect(() => fromBase64Url("abcde")).toThrow(TypeError);
  });
});

describe("withoutNulls", () => {
  it("drops null members at any depth and keeps falsy values", () => {
    expect(
      withoutNulls({
        a: null,
        b: 0,
        c: "",
        d: false,
        e: { f: null, g: [{ h: null, i: 1 }] },
      }),
    ).toEqual({ b: 0, c: "", d: false, e: { g: [{ i: 1 }] } });
  });
});

// The shape webauthn-rs sends in `options.publicKey`.
const creationJson = {
  rp: { id: "localhost", name: "Candela" },
  user: { id: "AQID", name: "trader_1", displayName: "trader_1" },
  challenge: "BAUG",
  pubKeyCredParams: [{ type: "public-key", alg: -7 }],
  timeout: 300000,
  attestation: "none",
  excludeCredentials: [{ type: "public-key", id: "Bwg", transports: ["internal"] }],
  authenticatorSelection: {
    residentKey: "preferred",
    userVerification: "required",
    authenticatorAttachment: null,
  },
  extensions: { credProps: true },
};

describe("creationOptions (fallback decoder)", () => {
  it("decodes the binary fields and keeps the rest", () => {
    const o = creationOptions(creationJson);
    expect([...(o.challenge as Uint8Array)]).toEqual([4, 5, 6]);
    expect([...(o.user.id as Uint8Array)]).toEqual([1, 2, 3]);
    expect(o.user.name).toBe("trader_1");
    expect(o.rp).toEqual({ id: "localhost", name: "Candela" });
    expect([...(o.excludeCredentials![0]!.id as Uint8Array)]).toEqual([7, 8]);
    expect(o.excludeCredentials![0]!.transports).toEqual(["internal"]);
    expect(o.timeout).toBe(300000);
    // null members are dropped, not passed to the browser.
    expect(o.authenticatorSelection).toEqual({
      residentKey: "preferred",
      userVerification: "required",
    });
  });
});

describe("requestOptions (fallback decoder)", () => {
  it("decodes the challenge and allowCredentials", () => {
    const o = requestOptions({
      challenge: "AQID",
      rpId: "localhost",
      userVerification: "required",
      allowCredentials: [{ type: "public-key", id: "BAU" }],
    });
    expect([...(o.challenge as Uint8Array)]).toEqual([1, 2, 3]);
    expect([...(o.allowCredentials![0]!.id as Uint8Array)]).toEqual([4, 5]);
    expect(o.allowCredentials![0]).not.toHaveProperty("transports");
    expect(o.rpId).toBe("localhost");
  });

  it("leaves allowCredentials out for usernameless sign-in", () => {
    const o = requestOptions({ challenge: "AQID", allowCredentials: [] });
    expect(o.allowCredentials).toEqual([]);
    expect(requestOptions({ challenge: "AQID" })).not.toHaveProperty("allowCredentials");
  });
});

describe("native parse functions", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("are used when the browser has them, with nulls removed", () => {
    const parseCreationOptionsFromJSON = vi.fn(() => ({ native: "create" }));
    const parseRequestOptionsFromJSON = vi.fn(() => ({ native: "get" }));
    vi.stubGlobal("PublicKeyCredential", {
      parseCreationOptionsFromJSON,
      parseRequestOptionsFromJSON,
    });
    expect(creationOptions(creationJson)).toEqual({ native: "create" });
    expect(parseCreationOptionsFromJSON).toHaveBeenCalledWith(
      expect.objectContaining({
        authenticatorSelection: {
          residentKey: "preferred",
          userVerification: "required",
        },
      }),
    );
    expect(requestOptions({ challenge: "AQID", hints: null })).toEqual({ native: "get" });
    expect(parseRequestOptionsFromJSON).toHaveBeenCalledWith({ challenge: "AQID" });
  });
});

describe("credentialToJson", () => {
  it("prefers the browser's toJSON()", () => {
    const json = { id: "x", native: true };
    expect(
      credentialToJson({
        id: "x",
        rawId: new ArrayBuffer(1),
        type: "public-key",
        response: {},
        toJSON: () => json,
      }),
    ).toBe(json);
  });

  it("encodes a registration response by hand", () => {
    const response = {
      clientDataJSON: bytes(1).buffer,
      attestationObject: bytes(2, 3).buffer,
      getTransports() {
        // Called with the response as `this`, like the DOM method.
        expect(this).toBe(response);
        return ["internal", "hybrid"];
      },
    };
    expect(
      credentialToJson({
        id: "BwgJ",
        rawId: bytes(7, 8, 9).buffer,
        type: "public-key",
        authenticatorAttachment: "platform",
        response,
        getClientExtensionResults: () => ({ credProps: { rk: true } }),
      }),
    ).toEqual({
      id: "BwgJ",
      rawId: "BwgJ",
      type: "public-key",
      authenticatorAttachment: "platform",
      clientExtensionResults: { credProps: { rk: true } },
      response: {
        clientDataJSON: "AQ",
        attestationObject: "AgM",
        transports: ["internal", "hybrid"],
      },
    });
  });

  it("encodes an assertion response by hand", () => {
    const json = credentialToJson({
      id: "BwgJ",
      rawId: bytes(7, 8, 9).buffer,
      type: "public-key",
      response: {
        clientDataJSON: bytes(1).buffer,
        authenticatorData: bytes(2).buffer,
        signature: bytes(3).buffer,
        userHandle: bytes(4).buffer,
      },
    });
    expect(json.response).toEqual({
      clientDataJSON: "AQ",
      authenticatorData: "Ag",
      signature: "Aw",
      userHandle: "BA",
    });
    expect(json.authenticatorAttachment).toBeNull();
    expect(json.clientExtensionResults).toEqual({});
  });

  it("sends a missing user handle as null", () => {
    const json = credentialToJson({
      id: "AQ",
      rawId: bytes(1).buffer,
      type: "public-key",
      response: {
        clientDataJSON: bytes(1).buffer,
        authenticatorData: bytes(2).buffer,
        signature: bytes(3).buffer,
        userHandle: null,
      },
    });
    expect(json.response.userHandle).toBeNull();
  });
});

describe("ceremonyFailure", () => {
  const dom = (name: string) => Object.assign(new Error("x"), { name });
  it("maps DOMException names", () => {
    expect(ceremonyFailure(dom("NotAllowedError"))).toBe("cancelled");
    expect(ceremonyFailure(dom("AbortError"))).toBe("aborted");
    expect(ceremonyFailure(dom("InvalidStateError"))).toBe("exists");
    expect(ceremonyFailure(dom("SecurityError"))).toBe("unsupported");
    expect(ceremonyFailure(dom("NotSupportedError"))).toBe("unsupported");
    expect(ceremonyFailure(dom("UnknownError"))).toBe("other");
  });
  it("leaves API errors and non-errors to the caller", () => {
    expect(ceremonyFailure(dom("ApiError"))).toBeNull();
    expect(ceremonyFailure("nope")).toBeNull();
  });
});

describe("suggestPasskeyName", () => {
  it("names browser and device", () => {
    expect(
      suggestPasskeyName(
        "Mozilla/5.0 (iPhone; CPU iPhone OS 18_2 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.2 Mobile/15E148 Safari/604.1",
      ),
    ).toBe("Safari on iPhone");
    expect(
      suggestPasskeyName(
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
      ),
    ).toBe("Chrome on Mac");
    expect(
      suggestPasskeyName(
        "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36",
      ),
    ).toBe("Chrome on Android");
    expect(
      suggestPasskeyName(
        "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0",
      ),
    ).toBe("Firefox on Linux");
    expect(
      suggestPasskeyName(
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0",
      ),
    ).toBe("Edge on Windows");
    // iPadOS reports itself as a Mac with a Mobile token.
    expect(
      suggestPasskeyName(
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.2 Mobile/15E148 Safari/604.1",
      ),
    ).toBe("Safari on iPad");
    expect(suggestPasskeyName("curl/8")).toBe("Passkey");
  });
});

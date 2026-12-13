import { describe, expect, it } from "vitest";
import {
  alignmentPositions,
  dataCodewords,
  encodeQr,
  formatBits,
  gfMul,
  qrSvgPath,
  rawDataModules,
  rsRemainder,
  versionBits,
} from "./qr";

describe("QR building blocks", () => {
  it("multiplies in GF(256)", () => {
    expect(gfMul(0, 0x53)).toBe(0);
    expect(gfMul(1, 0x53)).toBe(0x53);
    expect(gfMul(2, 0x80)).toBe(0x1d); // reduction by 0x11D
  });

  it("computes Reed–Solomon codewords (ISO 18004 1-M example)", () => {
    const data = [
      0x20, 0x5b, 0x0b, 0x78, 0xd1, 0x72, 0xdc, 0x4d, 0x43, 0x40, 0xec, 0x11, 0xec, 0x11,
      0xec, 0x11,
    ];
    expect(rsRemainder(data, 10)).toEqual([
      0xc4, 0x23, 0x27, 0x77, 0xeb, 0xd7, 0xe7, 0xe2, 0x5d, 0x17,
    ]);
  });

  it("knows the module counts and alignment positions", () => {
    expect(rawDataModules(1) / 8).toBe(26);
    expect(Math.floor(rawDataModules(7) / 8)).toBe(196);
    expect(Math.floor(rawDataModules(10) / 8)).toBe(346);
    expect(alignmentPositions(1)).toEqual([]);
    expect(alignmentPositions(2)).toEqual([6, 18]);
    expect(alignmentPositions(7)).toEqual([6, 22, 38]);
    expect(alignmentPositions(10)).toEqual([6, 28, 50]);
  });

  it("builds format and version information", () => {
    expect(formatBits(0)).toBe(0b101010000010010);
    expect(formatBits(5)).toBe(0b100000011001110);
    expect(versionBits(7)).toBe(0x07c94);
    expect(versionBits(10)).toBe(0x0a4d3);
  });

  it("encodes bytes with mode, length, terminator and padding", () => {
    const cw = dataCodewords(new TextEncoder().encode("ab"), 1);
    expect(cw).toHaveLength(16);
    // 0100 | 00000010 | 01100001 | 01100010 | 0000, then pad bytes.
    expect(cw.slice(0, 4)).toEqual([0x40, 0x26, 0x16, 0x20]);
    expect(cw.slice(4, 8)).toEqual([0xec, 0x11, 0xec, 0x11]);
  });
});

describe("encodeQr", () => {
  const isFinder = (m: boolean[][], x: number, y: number) =>
    m[y]![x] && m[y]![x + 6] && m[y + 6]![x] && m[y + 2]![x + 2] && !m[y + 1]![x + 1];

  it("picks the smallest version and draws the fixed patterns", () => {
    const qr = encodeQr("https://ntfy.example.com/q3Zb6x0r4yGmVt2kq9C1hS8dLw7pXe5N");
    expect(qr.version).toBe(4);
    expect(qr.size).toBe(33);
    const m = qr.modules;
    expect(isFinder(m, 0, 0)).toBe(true);
    expect(isFinder(m, qr.size - 7, 0)).toBe(true);
    expect(isFinder(m, 0, qr.size - 7)).toBe(true);
    // Timing pattern alternates between the finders.
    for (let i = 8; i < qr.size - 8; i++) expect(m[6]![i]).toBe(i % 2 === 0);
    // The dark module.
    expect(m[qr.size - 8]![8]).toBe(true);
    // Format bits match the chosen mask in both copies.
    const bits = formatBits(qr.mask);
    for (let i = 0; i <= 5; i++) expect(m[i]![8]).toBe(((bits >>> i) & 1) === 1);
    for (let i = 0; i < 8; i++)
      expect(m[8]![qr.size - 1 - i]).toBe(((bits >>> i) & 1) === 1);
  });

  it("uses 16-bit lengths and version info from version 10 on", () => {
    const qr = encodeQr("x".repeat(200));
    expect(qr.version).toBe(10);
    expect(qr.size).toBe(57);
  });

  it("refuses text that does not fit", () => {
    expect(() => encodeQr("x".repeat(214))).toThrow(RangeError);
  });

  it("renders an SVG path with a quiet zone", () => {
    const qr = encodeQr("a");
    const { path, viewBox } = qrSvgPath(qr);
    expect(viewBox).toBe(29);
    expect(path.startsWith("M4 4h1v1h-1z")).toBe(true);
  });
});

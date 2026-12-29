// Generates every app icon of every platform from ONE source SVG (brand/icon.svg).
//
//   pnpm icons
//
// To change the logo: replace brand/icon.svg (square 512×512 viewBox, full-bleed:
// draw the background too, iOS does not allow transparency) and run `pnpm icons`,
// then commit the files it lists. It writes:
//   - the web app's icons in apps/web/public/;
//   - the Linux hicolor icons in apps/linux/data/icons/ (SVG + PNG sizes);
//   - the Windows icon apps/windows/src/Candela.Desktop/Assets/Candela.ico (16–256 px);
//   - the Apple app icon sets in apps/apple/App/{macOS,iOS}/Assets.xcassets.
// The maskable web icon is the source scaled into the 80 % safe zone over a solid
// background; drop a brand/icon-maskable.svg next to it to control that variant.
// The desktop icons are the source cut into a rounded square with a margin, as
// those systems expect (macOS uses its own, larger margin and corner).
import { Resvg } from "@resvg/resvg-js";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "..");
const repo = resolve(root, "../..");
const brand = resolve(root, "brand");
const out = resolve(root, "public");

const tokens = JSON.parse(
  readFileSync(resolve(repo, "docs/design-tokens.json"), "utf8"),
) as {
  color: Record<string, { dark: string; light: string }>;
};
/** Fill behind the maskable safe zone and under any transparency. */
const background = tokens.color["bg.panel"]?.dark ?? "#131722";

/** The Linux app id: icon file names must start with it (Flatpak exports only those). */
const linuxId = "io.github.lofismusk.Candela";

const source = readFileSync(resolve(brand, "icon.svg"), "utf8");
const maskableSource = existsSync(resolve(brand, "icon-maskable.svg"))
  ? readFileSync(resolve(brand, "icon-maskable.svg"), "utf8")
  : padToSafeZone(source);

/** Maskable icons may be cropped to a circle of 80 % of the size: shrink to fit. */
function padToSafeZone(svg: string): string {
  const data = Buffer.from(svg).toString("base64");
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512">
  <rect width="512" height="512" fill="${background}"/>
  <image x="51.2" y="51.2" width="409.6" height="409.6" href="data:image/svg+xml;base64,${data}"/>
</svg>`;
}

/**
 * The source inside a rounded square: `margin` and `radius` are fractions of the
 * size. The artwork is inlined (not an `<image>`), so every SVG renderer draws it,
 * librsvg in GNOME included.
 */
function roundedSquare(svg: string, margin: number, radius: number): string {
  const open = svg.match(/<svg\b[^>]*>/);
  const viewBox = open?.[0].match(/viewBox="([^"]+)"/)?.[1];
  const end = svg.lastIndexOf("</svg>");
  if (!open || open.index === undefined || end < 0 || viewBox?.trim() !== "0 0 512 512") {
    throw new Error('brand/icon.svg must be one <svg> with viewBox="0 0 512 512"');
  }
  const inner = svg.slice(open.index + open[0].length, end).trim();
  const m = 512 * margin;
  const side = 512 - 2 * m;
  const r = 512 * radius;
  const scale = side / 512;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512">
  <defs><clipPath id="candela-icon-shape"><rect x="${m}" y="${m}" width="${side}" height="${side}" rx="${r}"/></clipPath></defs>
  <g clip-path="url(#candela-icon-shape)"><g transform="translate(${m} ${m}) scale(${scale})">
  ${inner}
  </g></g>
</svg>
`;
}

/** Linux and Windows: a small margin, so the icon lines up with others of the system. */
const desktopSource = roundedSquare(source, 0.0625, 0.11);
/** macOS: Apple's grid, an 824 px body in a 1024 px canvas with a 185 px corner. */
const macSource = roundedSquare(source, 100 / 1024, 185 / 1024);

function png(svg: string, size: number, opaque: boolean): Buffer {
  const resvg = new Resvg(svg, {
    fitTo: { mode: "width", value: size },
    background: opaque ? background : undefined,
  });
  return resvg.render().asPng();
}

/** A Windows .ico with one PNG image per size (Windows Vista and later read those). */
function ico(svg: string, sizes: number[]): Buffer {
  const images = sizes.map((size) => ({ size, data: png(svg, size, false) }));
  const header = Buffer.alloc(6 + 16 * sizes.length);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2); // 1 = icon
  header.writeUInt16LE(sizes.length, 4);
  let offset = header.length;
  images.forEach(({ size, data }, i) => {
    const entry = 6 + 16 * i;
    header.writeUInt8(size >= 256 ? 0 : size, entry); // 0 means 256
    header.writeUInt8(size >= 256 ? 0 : size, entry + 1);
    header.writeUInt8(0, entry + 2); // no palette
    header.writeUInt8(0, entry + 3);
    header.writeUInt16LE(1, entry + 4); // planes
    header.writeUInt16LE(32, entry + 6); // bits per pixel
    header.writeUInt32LE(data.length, entry + 8);
    header.writeUInt32LE(offset, entry + 12);
    offset += data.length;
  });
  return Buffer.concat([header, ...images.map((image) => image.data)]);
}

const json = (value: unknown) => `${JSON.stringify(value, null, 2)}\n`;
const xcodeInfo = { author: "xcode", version: 1 };

const outputs: [path: string, data: Buffer | string][] = [
  // Web app (apps/web/public).
  [resolve(out, "favicon.svg"), source],
  [resolve(out, "favicon-32.png"), png(source, 32, false)],
  // iOS fills transparency with black, so keep it opaque.
  [resolve(out, "apple-touch-icon.png"), png(source, 180, true)],
  [resolve(out, "icons/icon-192.png"), png(source, 192, false)],
  [resolve(out, "icons/icon-512.png"), png(source, 512, false)],
  [resolve(out, "icons/icon-maskable-512.png"), png(maskableSource, 512, true)],
];

// Linux: hicolor theme, installed to share/icons/hicolor by every package.
const hicolor = resolve(repo, "apps/linux/data/icons/hicolor");
outputs.push([resolve(hicolor, `scalable/apps/${linuxId}.svg`), desktopSource]);
for (const size of [16, 24, 32, 48, 64, 128, 256, 512]) {
  outputs.push([
    resolve(hicolor, `${size}x${size}/apps/${linuxId}.png`),
    png(desktopSource, size, false),
  ]);
}

// Windows: the exe, window, shortcut and installer icon.
outputs.push([
  resolve(repo, "apps/windows/src/Candela.Desktop/Assets/Candela.ico"),
  ico(desktopSource, [16, 20, 24, 32, 40, 48, 64, 128, 256]),
]);

// macOS: an asset catalog with every size of the classic icon set.
const macIcons = resolve(repo, "apps/apple/App/macOS/Assets.xcassets");
const macImages: { size: string; idiom: string; filename: string; scale: string }[] = [];
for (const points of [16, 32, 128, 256, 512]) {
  for (const scale of [1, 2]) {
    const filename = `icon_${points}x${points}${scale === 2 ? "@2x" : ""}.png`;
    macImages.push({
      size: `${points}x${points}`,
      idiom: "mac",
      filename,
      scale: `${scale}x`,
    });
    outputs.push([
      resolve(macIcons, "AppIcon.appiconset", filename),
      png(macSource, points * scale, false),
    ]);
  }
}
outputs.push([resolve(macIcons, "Contents.json"), json({ info: xcodeInfo })]);
outputs.push([
  resolve(macIcons, "AppIcon.appiconset/Contents.json"),
  json({ images: macImages, info: xcodeInfo }),
]);

// iOS: one opaque 1024 px image, the system rounds it.
const iosIcons = resolve(repo, "apps/apple/App/iOS/Assets.xcassets");
outputs.push([
  resolve(iosIcons, "AppIcon.appiconset/icon-1024.png"),
  png(source, 1024, true),
]);
outputs.push([resolve(iosIcons, "Contents.json"), json({ info: xcodeInfo })]);
outputs.push([
  resolve(iosIcons, "AppIcon.appiconset/Contents.json"),
  json({
    images: [
      {
        filename: "icon-1024.png",
        idiom: "universal",
        platform: "ios",
        size: "1024x1024",
      },
    ],
    info: xcodeInfo,
  }),
]);

for (const [file, data] of outputs) {
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, data);
  console.log(`icons: wrote ${relative(repo, file)}`);
}

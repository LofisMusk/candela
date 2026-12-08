// Generates every app icon in public/ from ONE source SVG (brand/icon.svg).
//
//   pnpm icons
//
// To change the logo: replace brand/icon.svg (square, full-bleed: draw the
// background too, iOS does not allow transparency) and run `pnpm icons`, then
// commit the files under public/. The maskable icon is the source scaled into
// the 80 % safe zone over a solid background; drop a brand/icon-maskable.svg
// next to it to control that variant yourself.
import { Resvg } from "@resvg/resvg-js";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "..");
const brand = resolve(root, "brand");
const out = resolve(root, "public");

const tokens = JSON.parse(
  readFileSync(resolve(root, "../../docs/design-tokens.json"), "utf8"),
) as { color: Record<string, { dark: string; light: string }> };
/** Fill behind the maskable safe zone and under any transparency. */
const background = tokens.color["bg.panel"]?.dark ?? "#131722";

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

function png(svg: string, size: number, opaque: boolean): Buffer {
  const resvg = new Resvg(svg, {
    fitTo: { mode: "width", value: size },
    background: opaque ? background : undefined,
  });
  return resvg.render().asPng();
}

const outputs: [path: string, data: Buffer | string][] = [
  ["favicon.svg", source],
  ["favicon-32.png", png(source, 32, false)],
  // iOS fills transparency with black, so keep it opaque.
  ["apple-touch-icon.png", png(source, 180, true)],
  ["icons/icon-192.png", png(source, 192, false)],
  ["icons/icon-512.png", png(source, 512, false)],
  ["icons/icon-maskable-512.png", png(maskableSource, 512, true)],
];

for (const [path, data] of outputs) {
  const file = resolve(out, path);
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, data);
  console.log(`icons: wrote ${relative(root, file)}`);
}

// Optional maintainer task when a source PNG changes. The static build uses
// the committed variants and does not require a browser or external codec.
import { createRequire } from "node:module";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { artwork, widths, file } from "./illustrations.mjs";

const { chromium } = createRequire(import.meta.url)(process.env.SILUNE_PLAYWRIGHT || "playwright");
const browser = await chromium.launch({ executablePath: process.env.SILUNE_CHROME || undefined });
try {
  const page = await browser.newPage({ offline: true });
  const output = new URL("artwork/", import.meta.url);
  await mkdir(output, { recursive: true });
  for (const [name, dimensions] of Object.entries(artwork)) {
    const bytes = await readFile(new URL("../assets/silune/" + name + ".png", import.meta.url));
    const variants = await page.evaluate(async ({ source, widths, dimensions }) => {
      const img = new Image();
      img.src = "data:image/png;base64," + source;
      await img.decode();
      if (img.naturalWidth !== dimensions.width || img.naturalHeight !== dimensions.height)
        throw Error("Update the illustration dimensions first");
      return widths.map((width) => {
        const canvas = document.createElement("canvas");
        canvas.width = width;
        canvas.height = Math.round(img.height * width / img.width);
        const ctx = canvas.getContext("2d");
        ctx.imageSmoothingQuality = "high";
        ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
        const url = canvas.toDataURL("image/webp", 0.94);
        if (!url.startsWith("data:image/webp;base64,")) throw Error("WebP encoder unavailable");
        return [width, url.split(",")[1]];
      });
    }, { source: bytes.toString("base64"), widths: widths(name), dimensions });
    for (const [width, payload] of variants) {
      const data = Buffer.from(payload, "base64");
      await writeFile(new URL(file(name, width), output), data);
      console.log(file(name, width), data.length);
    }
  }
} finally {
  await browser.close();
}

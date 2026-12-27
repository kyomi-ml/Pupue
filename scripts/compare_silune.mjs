// Compare the local fixture at 100% without modifying the reference PNGs.
import { createRequire } from "node:module";
import { readFile, writeFile } from "node:fs/promises";
import { pathToFileURL } from "node:url";
import { resolve } from "node:path";

const [preview, output] = process.argv.slice(2);
if (
  !preview ||
  !output ||
  resolve(preview) === resolve(output) ||
  !output.endsWith(".html")
)
  throw new Error(
    "Usage: node scripts/compare_silune.mjs preview.html report.html",
  );
const { chromium } = createRequire(import.meta.url)("playwright");
const paths = ["overview-ulx.png", "trigger-xl2586x.png"];
const screens = ["Обзор", "Триггер"];
const png = (bytes) => "data:image/png;base64," + bytes.toString("base64");
const browser = await chromium.launch({
  executablePath: process.env.SILUNE_CHROME || undefined,
});
const sections = [];
let failures = 0;
try {
  const page = await browser.newPage({
    offline: true,
    reducedMotion: "reduce",
    viewport: { width: 1422, height: 921 },
    deviceScaleFactor: 1,
  });
  await page.goto(pathToFileURL(preview).href);
  await page.locator("body.preview nav").waitFor({ timeout: 5000 });
  await page.evaluate(() => {
    document.body.classList.remove("preview");
    // Match the native SetWindowRgn silhouette around the full viewport.
    document.body.style.clipPath = "inset(0 round 36px)";
    dispatchEvent(new Event("resize"));
  });
  for (const [index, title] of screens.entries()) {
    if (index)
      await page.locator("nav").getByRole("button", { name: title, exact: true }).click();
    await page.mouse.move(0, 0);
    await page.locator(index ? ".zone img" : ".hero > img").waitFor();
    if (await page.getByRole("button", { name: /\b3D\b/i }).count())
      throw new Error(`Unexpected 3D control on ${title}`);
    await page.evaluate(async () => {
      await document.fonts.ready;
      await Promise.all([...document.images].map((img) => img.decode()));
      await new Promise((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(resolve)),
      );
    });
    const guides = await page.evaluate((index) => {
      const rows = [];
      function measure(label, selector, target, center = false) {
        const b = document.querySelector(selector).getBoundingClientRect();
        const coords = center
          ? [57 + b.x + b.width / 2, 45 + b.y + b.height / 2]
          : [57 + b.left, 45 + b.top, 57 + b.right, 45 + b.bottom];
        const actual = coords.map(Math.round);
        const error = Math.max(
          ...target.map((n, i) => (n === null ? 0 : Math.abs(actual[i] - n))),
        );
        rows.push({
          label,
          target: target.map((v) => v ?? "·"),
          actual: actual.slice(0, target.length),
          error,
        });
      }
      measure("Окно", ".shell", [57, 45, 1478, 965]);
      measure("Панель", "aside", [57, 45, 381]);
      [101, 137, 172].forEach((x, i) =>
        measure(
          "Кнопка " + (i + 1),
          ".traffic button:nth-child(" + (i + 1) + ")",
          [x, 79],
          true,
        ),
      );
      measure("Логотип", ".brand img", [88, 133]);
      measure("Поиск", ".search", [83, 225, 365, 275]);
      measure("Назад", ".arrow", [420]);
      measure("Заголовок", "header strong", [551]);
      measure("Пауза", ".pause", [1305]);
      if (index) {
        measure("Вкладки", ".tabs", [587, 231, 1269, 278]);
        measure("Область захвата", ".zone", [419, 351, 1444, 595]);
        measure("Параметры", ".params .card", [419, 666, 1444, 853]);
        measure("Применить", "footer .primary", [null, 884, 1445, 930]);
      } else {
        measure("Управление", ".management .card", [420, 470, 1444, 664]);
        measure("Устройство", ".hardware .card", [420, 743, 1444, 913]);
      }
      return rows;
    }, index);
    const failed = guides.filter((row) => row.error > 1);
    failures += failed.length;
    console.log(title, guides.length, "guides, outside tolerance", failed);
    const reference = await readFile(
      new URL("../planning/pupue-5/reference/" + paths[index], import.meta.url),
    );
    const capture = await page.screenshot({ animations: "disabled" });
    const rows = guides
      .map(
        (g) =>
          `<tr><th scope="row">${g.label}</th><td>${g.target.join("  ")}</td><td>${g.actual.join("  ")}</td><td class="${g.error > 1 ? "warn" : ""}">${g.error}</td></tr>`,
      )
      .join("");
    sections.push(`<section ${index ? "hidden" : ""}><div class="frame"><img alt="Макет ${title}" src="${png(reference)}"><img alt="Silune, тестовая сцена ${title}" src="${png(capture)}"></div>
      <details><summary>Контрольные координаты · ${title}</summary><p>Координаты отсчитаны от угла исходного макета 1536 × 1024. Порядок значений — слева, сверху, справа, снизу. Для трёх кнопок указан центр. Допуск ±1 px. Точка означает отсутствие контрольного значения.</p>
      <table><thead><tr><th>Элемент</th><th>Макет</th><th>Silune</th><th>Δ, px</th></tr></thead><tbody>${rows}</tbody></table></details></section>`);
  }
} finally {
  await browser.close();
}

await writeFile(
  output,
  `<!doctype html><html lang="ru"><meta charset="UTF-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Silune · Сравнение с макетами</title><style>
*{box-sizing:border-box}body{background:#101113;color:#eee;font:15px/1.5 system-ui;margin:20px auto;max-width:1462px;padding:0 20px}
header,nav,label{display:flex;align-items:center;gap:8px;flex-wrap:wrap}header{justify-content:space-between;margin-bottom:12px}
h1{font-size:20px;margin:0}button,nav{background:#242529;color:#ddd;padding:4px;border-radius:12px}
button{border:none;padding:7px 13px;font:inherit;cursor:pointer}button[aria-pressed=true]{background:#e8e9ea;color:#111;border-radius:9px}
input{accent-color:#e7e8e9}output{min-width:43px}p{color:#babcc2}
.frame{width:100%;aspect-ratio:1422/921;isolation:isolate;overflow:hidden;position:relative;background:black}
img{position:absolute;width:100%;inset:0}img:first-child{width:108.016878%;left:-4.008439%;top:-4.885993%}
img+img{opacity:var(--opacity,.5)}.diff img+img{mix-blend-mode:difference;opacity:1}
summary{cursor:pointer;margin-top:16px}table{width:100%;border-collapse:collapse;font-variant-numeric:tabular-nums}
th,td{text-align:left;padding:7px 4px;border-bottom:1px solid #393a3b;white-space:pre-wrap}.warn{color:#ffbc83}
</style><header><h1>Silune</h1><nav aria-label="Экран"><button aria-pressed="true">Обзор</button><button aria-pressed="false">Триггер</button></nav>
<nav aria-label="Сравнить"><button>Макет</button><button>Silune</button><button aria-pressed="true">Наложение</button><button>Различия</button></nav>
<label>Silune <input type="range" min="0" max="100" value="50"><output>50%</output></label></header>
${sections.join("")}
<p>В окне 1422 × 921 показан интерфейс с демонстрационными данными. Фон рабочего стола за пределами окна исключён. В режиме «Различия» совпадающие пиксели чёрные. Ползунок меняет долю Silune при наложении.</p>
<script>
const all=s=>[...document.querySelectorAll(s)],tabs=all("nav:first-of-type button"),modes=all("nav:last-of-type button"),slider=document.querySelector("input");
const select=(list,index)=>list.forEach((b,j)=>b.setAttribute("aria-pressed",j===index));
tabs.forEach((b,i)=>b.onclick=()=>{select(tabs,i);all("section").forEach((s,j)=>s.hidden=i!==j)});
function mix(p,diff=false){
 document.body.classList.toggle("diff",diff);document.body.style.setProperty("--opacity",p/100);slider.value=p;
 select(modes,diff?3:p===100?1:p===0?0:2);document.querySelector("output").value=diff?"Δ":p+"%";
}
modes.forEach((b,i)=>b.onclick=()=>mix([0,100,50,100][i],i===3));slider.oninput=()=>mix(+slider.value);
</script></html>`,
);
if (failures) process.exitCode = 1;

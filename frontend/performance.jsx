import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Card, Row, Action } from "./controls";
import { tr } from "./locale.mjs";
import { LONG_MS, measure } from "./performance-core.mjs";

// The editor owns the measurement so a switch away from Diagnostics can
// itself be measured. Hiding or closing the window still cancels it.
export function useMeasurement(call) {
  const active = useRef(null);
  const opening = useRef([]);
  const [running, setRunning] = useState(false);
  const [result, setResult] = useState(undefined);
  useLayoutEffect(() => {
    let id;
    function frame() {
      opening.current.push(performance.now());
      if (opening.current.length < 2) id = requestAnimationFrame(frame);
    }
    id = requestAnimationFrame(frame);
    return () => cancelAnimationFrame(id);
  }, []);

  useEffect(() => {
    function stop() {
      active.current?.abort();
    }
    function stopIfHidden() {
      if (document.hidden) stop();
    }
    document.addEventListener("visibilitychange", stopIfHidden);
    window.addEventListener("blur", stop);
    window.addEventListener("pagehide", stop);
    return () => {
      document.removeEventListener("visibilitychange", stopIfHidden);
      window.removeEventListener("blur", stop);
      window.removeEventListener("pagehide", stop);
      stop();
      active.current = null;
    };
  }, []);

  async function run() {
    if (active.current) {
      active.current.abort();
      return;
    }
    if (document.hidden) return;
    const controller = new AbortController();
    active.current = controller;
    setRunning(true);
    setResult(undefined);
    const output = await measure({
      signal: controller.signal,
      sample: () => (window.preview ? null : call("performanceSample")),
    });
    if (active.current !== controller) return;
    active.current = null;
    setResult(output && { ...output, opening: opening.current.slice() });
    setRunning(false);
  }
  return { running, run, result };
}

export function Performance({ ui }) {
  const { running, run, result } = ui.measurement;
  const t = text[ui.lang] || text.en;
  const number = (n) => n.toLocaleString(ui.lang, { maximumFractionDigits: 2 });
  const time = (n) => number(n) + " " + t.ms;
  const memory = (n) => number(n) + " MiB";
  const { frames, host, input, opening } = result || {};
  return (
    <Card title={t.title} className="performance">
      <Row title={running ? t.running : (window.preview ? "Preview" : "WebView2") + " · 3 " + tr("с")}>
        <Action onClick={run} disabled={!running && ui.busy}>
          {running ? tr("Отмена") : t.start}
        </Action>
      </Row>
      <div role="status" aria-live="polite">
        {result === undefined && (
          <p>
            {running ? tr("Переключайте разделы. Результат останется в диагностике.") : t.hint}
          </p>
        )}
        {result === null && <p>{t.stopped}</p>}
        {frames && (
          <>
            <Row title={tr("Открытие → rAF 1 / 2")}>
              {opening.length === 2 ? opening.map(time).join(" / ") : "—"}
            </Row>
            <Row title={tr("Ввод → rAF") + " · " + (input?.count ?? 0)}>
              {input ? "P95 " + time(input.p95) + " · Max " + time(input.max) : "—"}
            </Row>
            <Row title={t.intervals}>
              P50 {time(frames.p50)} · P95 {time(frames.p95)} · Max {time(frames.max)}
            </Row>
            <Row title={t.long + " > " + time(LONG_MS)}>
              {frames.long} / {frames.count}
            </Row>
            {host ? (
              <>
                <Row title="CPU">
                  {host.cpu == null ? "—" : number(host.cpu) + " %"}
                </Row>
                <Row title={t.working}>{memory(host.workingMiB)}</Row>
                <Row title={t.private}>{memory(host.privateMiB)}</Row>
              </>
            ) : (
              <p>{t.unavailable}</p>
            )}
            <p>{t.details}</p>
          </>
        )}
      </div>
    </Card>
  );
}

const text = {
  en: {
    title: "Interface performance",
    start: "Measure",
    running: "Measuring…",
    hint: "Keep this window visible. This checks WebView frame intervals and the host process for three seconds.",
    intervals: "Frame intervals",
    long: "Long intervals",
    working: "Working set",
    private: "Private memory",
    details:
      "WebView callback intervals can change with load and refresh rate. CPU is averaged across available cores. RAM is sampled at the end. Separate WebView2 processes are excluded.",
    unavailable: "Host counters unavailable. Frame timing still works.",
    stopped: "Measurement interrupted. Keep the window visible and retry.",
    ms: "ms",
  },
  ru: {
    title: "Производительность интерфейса",
    start: "Измерить",
    running: "Измерение…",
    hint: "Оставьте окно открытым на три секунды. Silune проверит интервалы кадров WebView и нагрузку основного процесса.",
    intervals: "Интервалы кадров",
    long: "Долгие интервалы",
    working: "Рабочий набор",
    private: "Частная память",
    details:
      "Интервалы вызовов WebView зависят от частоты экрана и нагрузки. Загрузка CPU усреднена по доступным ядрам, память измерена в конце теста. Отдельные процессы WebView2 не учитываются.",
    unavailable: "Счётчики процесса недоступны. Интервалы кадров измерены.",
    stopped: "Замер прерван. Оставьте окно видимым и повторите.",
    ms: "мс",
  },
  de: {
    title: "Leistung der Oberfläche",
    start: "Messen",
    running: "Messung läuft…",
    hint: "Das Fenster drei Sekunden sichtbar lassen. Silune misst die WebView-Bildintervalle und den Hostprozess.",
    intervals: "Bildintervalle",
    long: "Lange Intervalle",
    working: "Arbeitssatz",
    private: "Privater Speicher",
    details:
      "Die Abstände der WebView-Aufrufe hängen von Last und Bildfrequenz ab. Die CPU-Last wird über verfügbare Kerne gemittelt, der Speicher am Ende gemessen. Separate WebView2-Prozesse sind ausgenommen.",
    unavailable: "Prozessdaten fehlen. Bildintervalle wurden gemessen.",
    stopped:
      "Messung unterbrochen. Fenster sichtbar lassen und erneut versuchen.",
    ms: "ms",
  },
  es: {
    title: "Rendimiento de la interfaz",
    start: "Medir",
    running: "Midiendo…",
    hint: "Deja esta ventana visible durante tres segundos. Silune mide los intervalos entre fotogramas de WebView y el proceso principal.",
    intervals: "Intervalos de fotogramas",
    long: "Intervalos largos",
    working: "Memoria residente",
    private: "Memoria privada",
    details:
      "Los intervalos de WebView varían con la carga y la frecuencia de la pantalla. La CPU se promedia entre los núcleos disponibles y la memoria se mide al final. Se excluyen otros procesos de WebView2.",
    unavailable:
      "Contadores del proceso no disponibles. Se midieron los intervalos.",
    stopped:
      "Medición interrumpida. Deja la ventana visible y vuelve a intentarlo.",
    ms: "ms",
  },
  fr: {
    title: "Performances de l’interface",
    start: "Mesurer",
    running: "Mesure en cours…",
    hint: "Gardez cette fenêtre visible pendant trois secondes. Silune mesure les intervalles entre images de WebView et la charge du processus principal.",
    intervals: "Intervalles entre images",
    long: "Intervalles longs",
    working: "Mémoire résidente",
    private: "Mémoire privée",
    details:
      "Les intervalles de WebView varient selon la charge et la fréquence de l’écran. La charge CPU est moyennée sur les cœurs disponibles et la mémoire est mesurée à la fin. Les autres processus WebView2 sont exclus.",
    unavailable: "Compteurs du processus indisponibles. Intervalles mesurés.",
    stopped: "Mesure interrompue. Gardez cette fenêtre visible et réessayez.",
    ms: "ms",
  },
  pt: {
    title: "Desempenho da interface",
    start: "Medir",
    running: "Medindo…",
    hint: "Mantenha a janela visível por três segundos. O Silune mede os intervalos entre quadros do WebView e a carga do processo principal.",
    intervals: "Intervalos entre quadros",
    long: "Intervalos longos",
    working: "Memória residente",
    private: "Memória privada",
    details:
      "Os intervalos do WebView variam com a carga e a taxa de atualização. O uso de CPU é a média dos núcleos disponíveis, e a memória é medida no final. Outros processos do WebView2 ficam de fora.",
    unavailable: "Contadores do processo indisponíveis. Intervalos medidos.",
    stopped: "Medição interrompida. Mantenha a janela visível e tente de novo.",
    ms: "ms",
  },
  tr: {
    title: "Arayüz performansı",
    start: "Ölç",
    running: "Ölçülüyor…",
    hint: "Pencereyi üç saniye görünür tutun. Silune, WebView kare aralıklarını ve ana işlemin yükünü ölçer.",
    intervals: "Kare aralıkları",
    long: "Uzun aralıklar",
    working: "Çalışma kümesi",
    private: "Özel bellek",
    details:
      "WebView çağrı aralıkları yüke ve ekran yenileme hızına bağlıdır. CPU kullanımı mevcut çekirdeklerin ortalamasıdır. Bellek sonda ölçülür. Ayrı WebView2 işlemleri sayılmaz.",
    unavailable: "İşlem sayaçları kullanılamıyor. Kare aralıkları ölçüldü.",
    stopped: "Ölçüm kesildi. Pencereyi görünür tutup tekrar deneyin.",
    ms: "ms",
  },
  zh: {
    title: "界面性能",
    start: "测量",
    running: "正在测量…",
    hint: "请保持窗口可见三秒钟。Silune 将测量 WebView 帧间隔及主进程负载。",
    intervals: "帧间隔",
    long: "长间隔",
    working: "工作集",
    private: "专用内存",
    details:
      "WebView 回调间隔受负载和刷新率影响。CPU 使用率为可用核心的平均值，内存在结束时测量。不包括独立的 WebView2 进程。",
    unavailable: "进程计数器不可用。帧间隔已测量。",
    stopped: "测量中断。请保持窗口可见后重试。",
    ms: "毫秒",
  },
  ja: {
    title: "インターフェースの性能",
    start: "測定",
    running: "測定中…",
    hint: "このウィンドウを 3 秒間表示したままにしてください。WebView のフレーム間隔とホストプロセスの負荷を測定します。",
    intervals: "フレーム間隔",
    long: "長い間隔",
    working: "ワーキングセット",
    private: "プライベートメモリ",
    details:
      "WebView の呼び出し間隔は負荷とリフレッシュレートで変わります。CPU は利用可能なコアの平均値で、メモリは終了時の値です。別の WebView2 プロセスは含みません。",
    unavailable:
      "プロセス情報は取得できませんが、フレーム間隔は測定できました。",
    stopped:
      "測定が中断されました。ウィンドウを表示したまま再試行してください。",
    ms: "ミリ秒",
  },
  ko: {
    title: "인터페이스 성능",
    start: "측정",
    running: "측정 중…",
    hint: "창을 3초 동안 표시해 두세요. WebView 프레임 간격과 호스트 프로세스 부하를 측정합니다.",
    intervals: "프레임 간격",
    long: "긴 간격",
    working: "작업 집합",
    private: "전용 메모리",
    details:
      "WebView 콜백 간격은 부하와 화면 주사율에 따라 달라집니다. CPU 사용률은 사용 가능한 코어 평균이며 메모리는 종료 시 측정합니다. 별도의 WebView2 프로세스는 제외합니다.",
    unavailable:
      "프로세스 카운터를 사용할 수 없습니다. 프레임 간격은 측정했습니다.",
    stopped: "측정이 중단되었습니다. 창을 표시한 채로 다시 시도하세요.",
    ms: "밀리초",
  },
};

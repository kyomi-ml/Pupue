import React, { useEffect, useRef, useState } from "react";
import {
  Check,
  ChevronRight,
  Monitor,
  Mouse,
  Pin,
  Expand,
  ArrowLeft,
  Volume2,
  Box,
  FlaskConical,
  ShieldCheck,
  RefreshCw,
  X,
  SlidersHorizontal,
  Laptop,
} from "lucide-react";
import { Action, Row, Card, Select, Switch, PauseButton } from "./controls";
import { tr } from "./locale.mjs";
import { studioText } from "./studio-i18n.mjs";
import { frame } from "./bridge";
import { play } from "./feedback";
export const themes = [
  ["auto", "Auto"],
  ["ulx", "Finalmouse ULX"],
  ["superlight", "G Pro X Superlight"],
  ["viper", "Viper V3 Pro"],
  ["zowie", "ZOWIE U2"],
  ["pulsar", "Pulsar X2"],
  ["lamzu", "Lamzu Atlantis"],
  ["rival", "SteelSeries Rival 3"],
  ["generic", "USB Mouse"],
];
const sizes = [
  ["nano", "Nano · 220 × 48"],
  ["mini", "Mini · 320 × 112"],
  ["compact", "Compact · 385 × 220"],
];
export const languages = [
  ["ru", "Русский"],
  ["en", "English"],
  ["de", "Deutsch"],
  ["fr", "Français"],
  ["es", "Español"],
  ["pt", "Português"],
  ["tr", "Türkçe"],
  ["zh", "简体中文"],
  ["ko", "한국어"],
  ["ja", "日本語"],
  ["auto", "Auto"],
];
function LanguagePicker({ ui }) {
  return (
    <Select
      id="language"
      name={studioText(ui.lang, "language")}
      value={ui.prefs.lang ?? (ui.data.firstRun ? "auto" : "ru")}
      options={languages}
      change={(v) => ui.preference("lang", v)}
    />
  );
}
export function StudioPreferences({ ui }) {
  const t = (key) => studioText(ui.lang, key);
  const [vol, volume] = useState(ui.prefs.soundVolume ?? 50);
  const fx = t("sounds");
  const size = t("widget");
  const image = t("model");
  return (
    <Card title={t("personalise")} className="personal">
      <Row title={t("language")}>
        <LanguagePicker ui={ui} />
      </Row>
      <Row title={size}>
        <Select
          id="compact-size"
          name={size}
          options={[["", t("classic")], ...sizes]}
          value={ui.prefs.compactSize ?? ""}
          change={(v) => ui.preference("compactSize", v || undefined)}
        />
      </Row>
      <Row title={image}>
        <Select
          id="mouse-style"
          name={image}
          options={themes}
          value={ui.prefs.mouseTheme ?? "auto"}
          change={(v) => ui.preference("mouseTheme", v)}
        />
        <Action title="3D" onClick={() => ui.inspect("mouse")}>
          <Box />
        </Action>
      </Row>
      <Row title={fx}>
        <Action
          disabled={!ui.sound || !ui.prefs.uiSounds}
          onClick={() => play("complete", vol)}
        >
          {t("listen")}
        </Action>
        <Switch
          name={fx}
          value={!!ui.prefs.uiSounds}
          onChange={(v) => ui.preference("uiSounds", v)}
        />
      </Row>
      <Row title={t("volume")}>
        <input
          type="range"
          min="0"
          max="100"
          step="1"
          value={vol}
          disabled={!ui.sound || !ui.prefs.uiSounds}
          aria-label={fx}
          onChange={(e) => volume(+e.target.value)}
          onPointerUp={(e) =>
            ui.preference("soundVolume", +e.currentTarget.value)
          }
          onKeyUp={(e) => ui.preference("soundVolume", +e.currentTarget.value)}
          onBlur={(e) => {
            if (vol !== ui.prefs.soundVolume) ui.preference("soundVolume", vol);
          }}
        />
        <span>{vol}%</span>
      </Row>
      <Row title={t("tour")}>
        <Action onClick={ui.welcome}>{t("show")}</Action>
      </Row>
    </Card>
  );
}
export function ModelDialog({ children, onClose, title, className = "" }) {
  const ref = useRef(null);
  useEffect(() => {
    const el = ref.current,
      prev = document.activeElement;
    el.showModal();
    return () => {
      el.close();
      if (prev?.isConnected) prev.focus({ preventScroll: true });
    };
  }, []);
  return (
    <dialog
      aria-label={title}
      className={"studioDialog " + className}
      ref={ref}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
    >
      <button
        className="dismiss glass"
        aria-label={tr("Закрыть")}
        onClick={onClose}
      >
        <X size={25} />
      </button>
      {children}
    </dialog>
  );
}
export function Welcome({ ui, done }) {
  const [step, stage] = useState(0);
  const t = (key) => studioText(ui.lang, key);
  const devices = ui.devices;
  const captions = [
    t("welcome"),
    t("devices"),
    t("profile"),
    t("setup"),
    t("ready"),
  ];
  const probe = ui.s.lastProbe;
  const next = () => stage((v) => Math.min(4, v + 1));
  return (
    <ModelDialog onClose={() => done(false)} title="Silune" className="welcome">
      <div className="welcomeArt">
        <img src={ui.pics.logo} alt="" />
        <div>Silune</div>
        <small>{ui.data.version}</small>
      </div>
      <div className="welcomeText">
        <div className="progressSteps" aria-hidden>
          {captions.map((_, i) => (
            <i key={i} className={i <= step ? "passed" : ""} />
          ))}
        </div>
        <div className="walkPane" key={step}>
          <h2>{captions[step]}</h2>
          {step === 0 && (
            <>
              <p>{t("intro")}</p>
              <Row title={t("language")}>
                <LanguagePicker ui={ui} />
              </Row>
            </>
          )}
          {step === 1 && (
            <>
              <p>{t("discovery")}</p>
              <div className="devicesList">
                {devices.mice?.map((m) => (
                  <div key={m.index}>
                    <Mouse />
                    {m.name}
                  </div>
                ))}
                {devices.monitors?.map((m) => (
                  <div key={m.index}>
                    <Monitor />
                    {m.width} × {m.height} {m.hz ? " · " + m.hz + " Hz" : ""}
                  </div>
                ))}
                <div>
                  <Laptop />
                  {tr(ui.device.text)}{" "}
                  {probe?.ok ? " · v" + probe.firmware : ""}
                </div>
              </div>
              {ui.s.standalone && (
                <Action disabled={ui.busy} onClick={() => ui.perform(ui.probe)}>
                  {tr("Проверить подключение")}
                </Action>
              )}
            </>
          )}
          {step === 2 && (
            <>
              <ShieldCheck size={44} />
              <p>{ui.data.firstRun ? t("newProfile") : t("previous")}</p>
              <small>{t("local")}</small>
            </>
          )}
          {step === 3 && (
            <>
              <Row title={tr("Масштаб интерфейса")}>
                <Select
                  name={tr("Масштаб интерфейса")}
                  id="introScale"
                  options={[
                    [90, "90%"],
                    [100, "100%"],
                    [110, "110%"],
                  ]}
                  value={ui.prefs.scale ?? 100}
                  change={(v) => ui.preference("scale", v)}
                />
              </Row>
              {["still", "opaque", "uiSounds"].map((key, i) => {
                const label = [
                  tr("Уменьшить движение"),
                  tr("Уменьшить прозрачность"),
                  tr("Звуки"),
                ][i];
                return (
                  <Row key={key} title={label}>
                    <Switch
                      name={label}
                      value={ui.prefs[key]}
                      onChange={(v) => ui.preference(key, v)}
                    />
                  </Row>
                );
              })}
            </>
          )}
          {step === 4 && (
            <>
              <p>{t("start")}</p>
              <div className="tourLinks">
                {[
                  [8, FlaskConical, "Silune Lab"],
                  [4, SlidersHorizontal, tr("Профили")],
                ].map(([p, I, title]) => (
                  <Action key={p} onClick={() => done(true, p)}>
                    <I />
                    {title}
                    <ChevronRight />
                  </Action>
                ))}
              </div>
            </>
          )}
        </div>
        <div className="tourActions">
          {step > 0 ? (
            <Action onClick={() => stage(step - 1)}>
              <ArrowLeft />
              {tr("Назад")}
            </Action>
          ) : (
            <Action onClick={() => done(true)}>{t("skip")}</Action>
          )}
          <Action primary onClick={() => (step === 4 ? done(true) : next())}>
            {step === 4 ? tr("Обзор") : t("next")} <ChevronRight />
          </Action>
        </div>
      </div>
    </ModelDialog>
  );
}
export function Compact({ ui, pinned, pin }) {
  const size = ui.prefs.compactSize ?? "classic";
  const nano = size === "nano";
  const label = tr(ui.device.text);
  return (
    <div className={"widget size-" + size}>
      <div className="widgetTop">
        <img src={ui.pics.logo} alt="" />
        <strong>Silune</strong>
        <button
          className="pin"
          aria-label={tr("Поверх окон")}
          aria-pressed={pinned}
          onClick={() => {
            pin(!pinned);
            frame(pinned ? "unpin" : "pin");
          }}
        >
          <Pin size={16} />
        </button>
        <button aria-label={tr("Вернуться")} onClick={ui.compact}>
          <Expand size={18} />
        </button>
      </div>
      {!nano && (
        <div className="widgetContent">
          <div>
            <span className={"signal " + ui.device.kind} />
            {label}
          </div>
          {size !== "mini" && (
            <small>
              {ui.device.firmware
                ? "Leonardo v" +
                  ui.device.firmware +
                  " · RawHID v" +
                  ui.device.protocol
                : studioText(ui.lang, "localProfile")}
            </small>
          )}
          {ui.s.standalone ? (
            <button
              className="glass"
              disabled={ui.busy}
              onClick={() => ui.command("reconnect")}
            >
              <RefreshCw size={17} />
              {tr("Проверить")}
            </button>
          ) : (
            <PauseButton {...ui} />
          )}
        </div>
      )}
    </div>
  );
}

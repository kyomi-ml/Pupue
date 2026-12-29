import React, { useEffect, useRef, useState } from "react";
import {
  Check,
  ChevronRight,
  Monitor,
  Video,
  ArrowLeft,
  Volume2,
  FlaskConical,
  ShieldCheck,
  X,
  Film,
} from "lucide-react";
import { Action, Row, Card, Select, Switch } from "./controls";
import { tr } from "./locale.mjs";
import { recordText } from "./recording-strings.mjs";
import { studioText } from "./studio-i18n.mjs";
import { play } from "./feedback";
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
      value={ui.languageMode}
      options={languages}
      change={(v) => ui.preference("lang", v)}
    />
  );
}
export function StudioPreferences({ ui }) {
  const t = (key) => studioText(ui.lang, key);
  const [vol, volume] = useState(ui.prefs.soundVolume ?? 50);
  const fx = t("sounds");
  return (
    <Card title={t("personalise")} className="personal">
      <Row title={t("language")}>
        <LanguagePicker ui={ui} />
      </Row>
      {ui.controller&&<Row title={tr("Звуки")}>
        <Switch
          disabled={ui.busy}
          name={tr("Звуки")}
          value={ui.sound}
          onChange={(v) => ui.toggleSetting("sound", v)}
        />
      </Row>}
      <Row title={fx}>
        <Action
          disabled={!ui.sound || !ui.prefs.uiSounds || !vol}
          onClick={() => play("complete", vol)}
        >
          {t("listen")}
        </Action>
        <Switch
          name={fx}
          disabled={!ui.sound}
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
          aria-label={t("volume")}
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
export function StudioDialog({ children, onClose, title, className = "" }) {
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
  const captions = [
    t("welcome"),
    t("devices"),
    t("profile"),
    t("setup"),
    t("ready"),
  ];
  const next = () => stage((v) => Math.min(4, v + 1));
  return (
    <StudioDialog onClose={() => done(false)} title="Silune" className="welcome">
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
                {ui.data.monitors?.map((m) => (
                  <div key={m.index}>
                    <Monitor />
                    {m.width} × {m.height} {m.hz ? " · " + m.hz + tr(" Гц") : ""}
                  </div>
                ))}
              </div>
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
                  t("sounds"),
                ][i];
                return (
                  <Row key={key} title={label}>
                    <Switch
                      name={label}
                      value={ui.prefs[key]}
                        disabled={key === "uiSounds" && !ui.sound}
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
                  [9, Video, recordText(ui.lang,"title")],
                  [10, Film, recordText(ui.lang,"clips")],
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
    </StudioDialog>
  );
}

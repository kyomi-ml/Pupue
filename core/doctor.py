"""Passive diagnostics. The dashboard reads snapshots and never polls the controller."""
from pathlib import Path

from . import __version__, config, diagnostics, firmware_update, image_info, integrity, paths, release


def _startup(profile):
    rows = []
    failed = False
    try:
        # Inspect the primary once. Never mix a backup or a different revision
        # with the bytes whose seal and protection are being reported.
        content = config._read_file(Path(profile))
        data, problems = config.validate(dict(config.DEFAULTS, **config._decode_config(content)))
        verified = not problems and integrity.check(data)[0]
        if not verified:
            rows.append(("Профиль", "Проверьте --recovery и резервную копию", "warn"))
            failed = True
        elif config._is_protected(content):
            rows.append(("Профиль", "Настройки проверены · ключ защищён Windows", "good"))
        else:
            rows.append(("Профиль", "Ключ не защищён · откройте --recovery", "warn"))
        if data.get("max_frame_age_ms"):
            rows.append(("Старое поле", "max_frame_age_ms не фильтрует кадры, оставлен для печати профиля", "muted"))
    except Exception:
        rows.append(("Профиль", "Ошибка чтения · откройте --recovery", "warn"))
        failed = True
    if paths.is_frozen():
        try:
            info = release.verify_release(paths.app_dir(), version=__version__, variant="pupue")
            if info["build_inputs"]["firmware-manifest.json"] != firmware_update._MANIFEST_SHA256:
                raise ValueError("Bundle mismatch")
            rows.append(("Программа", "Хеши EXE и прошивки совпадают", "good"))
        except Exception:
            rows.append(("Программа", "Проверьте комплект поставки через --recovery", "warn"))
            failed = True
    else:
        rows.append(("Программа", "Запуск из исходников", "muted"))
    try:
        image = image_info.bundled()
        rows.append(("Образ в Pupue", f"{image['short_id']} · FW {image['firmware']} · протокол {image['protocol']}", "good"))
    except Exception:
        image = None
        rows.append(("Образ в Pupue", "Проверка образа не пройдена · замените комплект", "warn"))
        failed = True
    return rows, image, failed


def startup(profile, *, session=None):
    rows, image, _failed = _startup(profile)
    if session is not None:
        session.bundled_image = image
    return rows


def live(trigger):
    rows = []
    if trigger.dry_run:
        rows.append(("Плата и USB", "Проверка без подключения", "muted"))
    elif trigger.error and not trigger._setup_done:
        rows.append(("Запуск", "Сбой · откройте диагностику D", "warn"))
    elif not getattr(trigger, "_setup_done", False):
        rows.append(("Плата и USB", "Подключение…", "muted"))
    elif not getattr(trigger, "_board_was_connected", False) or not trigger.link:
        rows.append(("Плата и USB", "Нет связи · проверьте кабель и профиль", "warn"))
    else:
        rows.append(("Плата", f"Согласовано · FW {trigger._firmware} · протокол {trigger._protocol}", "good"))
        observed = trigger._board_stats or {}
        if observed and not trigger.paused and trigger.clock() - trigger._board_stats_at <= 2:
            image = getattr(getattr(trigger, "_recorder", None), "bundled_image", None)
            rows.extend(image_info.board_rows(image, observed, getattr(trigger.link, "controller_health", None)))
        detected = observed.get("mouse_ready")
        rows.append(("Мышь", "Подключена" if detected else "Проверьте приёмник в Shield" if detected is False
                     else "Ожидаю данные", "good" if detected else "warn" if detected is False else "muted"))
    status = trigger.capture_health()
    if trigger.paused or not trigger.trigger_on:
        rows.append(("Захват", "Пауза" if trigger.paused else "Выключен", "muted"))
    elif status["diagnosis"] == "reopening display" or trigger._errors and not trigger._frames:
        rows.append(("Захват", "Проверьте доступность выбранного экрана", "warn"))
    elif trigger._frames:
        rows.append(("Захват", f"{status['backend']} · лимит {trigger._capture_hz} FPS", "good"))
    else:
        rows.append(("Захват", "Ожидаю первый кадр", "muted"))
    return rows


def advice(point, status=None, post=None):
    rows = []
    if status in ("fault", "open"):
        rows.append(("Завершение", "Сеанс прервался · проверьте последнюю запись в «Повторе»", "warn"))
    if point.get("timeouts") or point.get("io") or point.get("reconnects"):
        rows.append(("Канал USB", "Проверьте кабель платы и порт без USB-хаба", "warn"))
    if point.get("disconnects"):
        rows.append(("Переподключения", "Проверьте приёмник и питание через Hardware Lab", "warn"))
    if point.get("errors") or point.get("reopens") or point.get("switches"):
        rows.append(("Экран", "Сверьте номер монитора и доступность источника в D", "warn"))
    if point.get("stalls") or point.get("gaps", 0) > max(2, point.get("frames", 0) / 100):
        rows.append(("Задержки", f"До {point.get('gap_ms', 0)} мс · сравните p95 и CPU в «Графиках»", "warn"))
    post = post or {}
    if post.get("poll_errors") or post.get("host_recovery_pending"):
        rows.append(("Опрос Shield", "Проверьте контакт Shield и повторите замер Hardware Lab", "warn"))
    if post.get("policy_reports"):
        rows.append(("Размер отчёта", "Сверьте длину пакета в профиле с отчётом мыши", "warn"))
    if type(post.get("movement_overflows")) is int and post["movement_overflows"]:
        rows.append(("Буфер мыши", "Досрочная отправка для сохранения движения и прокрутки", "muted"))
    if post.get("eeprom_fault"):
        rows.append(("Память платы", "Сохраните копию и проверьте журнал контроллера", "warn"))
    if not any(tone == "warn" for _, _, tone in rows):
        rows.append(("Состояние", "Сбоев по счётчикам нет" if point.get("frames") else "Недостаточно данных",
                     "good" if point.get("frames") else "muted"))
    return rows


def run(profile):
    from .runtime import journal
    checks, image, failed = _startup(profile)
    recent = journal._recent(journal._folder(), limit=1)
    rows = list(checks)
    if recent:
        file, data = recent[0]
        rows.append(("Последний сеанс", file.stem[8:], None))
        rows.extend(advice(data["samples"][-1], data["status"]))
    else:
        rows.append(("Сеансы", "Нет сохранённых замеров", "muted"))
    lab = journal.last_lab()
    if lab:
        rows.append(("Hardware Lab", "Последний локальный замер", None))
        rows.extend(journal._lab_rows(lab))
        rows.extend(image_info.board_rows(image, lab.get("resources")))
        rows.extend(r for r in advice({}, post=lab.get("bridge_deltas")) if r[2] == "warn")
    diagnostics.print_rows(rows)
    return int(failed)

"""Local, named dashboard presets. Credentials and runtime flags never enter presets."""

import json
import re
from pathlib import Path

from .. import codec, config, hotkeys, profile_history


FIELDS = {
    "ui_compact": "Компактный вид", "ui_shimmer": "Анимация",
    "monitor": "Монитор", "gate_button": "Удержание", "toggle_key": "Контроллер",
    "zone": "Сторона зоны", "zone_width": "Ширина",
    "zone_height": "Высота", "zone_offset_x": "Сдвиг по X", "zone_offset_y": "Сдвиг по Y",
}
# A saved preset from before 3.1.9 also carries the removed ai_key.
_RETIRED = frozenset({"ai_key"})
_LEGACY_KEYS = frozenset(FIELDS) | _RETIRED
FIELDS.update({
    "ui_mini": "Мини", "ui_resources": "Ресурсы ПК", "ui_eco": "Экономия",
    "ui_theme": "Палитра", "ui_speed": "Скорость полос", "ui_order": "Верхняя строка",
})
_V25_KEYS = frozenset(FIELDS) | _RETIRED
FIELDS.update({
    "ui_color": "Свой цвет", "ui_stripe_width": "Ширина полос", "ui_glow": "Свечение",
    "ui_motion": "Шлейф", "ui_density": "Плотность", "ui_intro": "Заставка",
    "capture_fps": "Лимит FPS",
})
LOCAL_KEYS = "ptadcgfrbmwvshku"
MAX_PRESETS = 9
_RESERVED = {hotkeys.VK[name] for name in LOCAL_KEYS} | {0x1B, 0x0D, 0x08, 0x25, 0x26, 0x27, 0x28}
_NAME = re.compile(r"[\w][\w .-]{0,23}")


def _overlap(first, second):
    # A generic modifier also receives either side-specific physical press.
    return first == second or any(
        (first == parent and second in sides) or (second == parent and first in sides)
        for parent, sides in ((0x10, (0xA0, 0xA1)), (0x11, (0xA2, 0xA3)), (0x12, (0xA4, 0xA5))))


def binding_conflicts(data):
    issues = []
    seen = []
    gate = data.get("gate_button", config.DEFAULTS["gate_button"])
    if not data.get("always_enabled", False):
        if codec.gate_kind(gate, default=("invalid", None))[0] == "invalid":
            issues.append("Неизвестная кнопка удержания")
        else:
            button = codec.gate_hotkey_name(gate)
            if button:
                seen.append(("Удержание", hotkeys._vk(button)))
    for field in ("toggle_key",):
        key = str(data.get(field, config.DEFAULTS[field]) or "").strip()
        if not key:
            continue
        code = hotkeys._vk(key)
        label = FIELDS[field]
        if code is None:
            issues.append(f"{label} · неизвестная клавиша")
        elif code in _RESERVED:
            issues.append(f"{label} · {key.upper()} занята панелью")
        else:
            for other, previous in seen:
                if _overlap(previous, code):
                    issues.append(f"{label} и «{other}» используют одну клавишу")
            seen.append((label, code))
    return tuple(issues)


def snapshot(data):
    return {field: data.get(field, config.DEFAULTS[field]) for field in FIELDS}


def _check(fields):
    if not isinstance(fields, dict) or fields.keys() != FIELDS.keys():
        raise ValueError("Invalid preset fields")
    for field, value in fields.items():
        if (type(value) is not type(config.DEFAULTS[field])
                or isinstance(value, str) and len(value) > 32):
            raise ValueError("Invalid preset data")
    normalized, _ = config.validate({**config.DEFAULTS, **fields})
    if fields != snapshot(normalized):
        raise ValueError("Invalid preset data")
    issues = binding_conflicts(fields)
    if issues:
        raise ValueError(issues[0])


def _path(path):
    path = Path(path).resolve()
    preset_file = path.with_name(f".{path.name}.profiles.json")
    if preset_file.is_symlink():
        raise ValueError("Invalid preset path")
    return preset_file


def presets(path):
    file = _path(path)
    try:
        with file.open("rb") as source:
            raw = source.read(65537)
    except FileNotFoundError:
        return {}
    if len(raw) > 65536:
        raise ValueError("Oversize preset list")
    # A preset's top-level keys are user-chosen names, not profile fields.
    items = config._decode_config(raw, encrypted=True)
    if len(items) > MAX_PRESETS or len({name.casefold() for name in items}) != len(items):
        raise ValueError("Invalid preset list")
    for name, fields in items.items():
        if not _NAME.fullmatch(name) or name.strip() != name:
            raise ValueError("Invalid preset name")
        # Migrate only the complete previous schema, never an arbitrary subset.
        if isinstance(fields, dict) and fields.keys() in (_LEGACY_KEYS, _V25_KEYS):
            items[name] = fields = snapshot(
                {key: value for key, value in fields.items() if key not in _RETIRED})
        _check(fields)
    return items


def edit(path, name, data, *, previous=None):
    """Create, overwrite or delete after checking the version the user reviewed."""
    file = _path(path)
    if not _NAME.fullmatch(name) or name.strip() != name:
        raise ValueError("Invalid preset name")
    with config._save_lock(file):
        items = presets(path)
        if items.get(name) != previous:
            raise ValueError("Preset changed")
        if data is None:
            if name not in items:
                raise ValueError("No such preset")
            del items[name]
        else:
            if name not in items and (len(items) >= MAX_PRESETS or
                                      any(key.casefold() == name.casefold() for key in items)):
                raise ValueError("Preset name unavailable")
            items[name] = snapshot(data)
            _check(items[name])
        content = json.dumps(items, ensure_ascii=False, indent=2, allow_nan=False)
        config._replace_file(file, (content + "\n").encode())
    return items


def revision(path, revision_id):
    """Return only the editable fields after verifying the archived file and seal."""
    _, checked = profile_history._selected(path, revision_id)
    return {**snapshot(checked), "profile_name": checked.get("profile_name", "")}

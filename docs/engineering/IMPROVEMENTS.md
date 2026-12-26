## Статус реализации — 4.1.0 (2026-12-25/26)

Программа улучшений из аудита 4.1.0 реализована в ветке `feature/unibot-aim-assist` (см. `CHANGELOG.md`, `STATUS.md`, `QA-4.1.0.md`). Ниже — краткое соответствие; полный старый аудит/статус 4.0.0 оставлены как история.

| Направление | Реализовано | Доказательство |
| --- | --- | --- |
| Печать профиля | v5 покрывает все 86 DEFAULTS (aim/safety/capture); old v2-v4 valid; `seal_ok`, save отказывает invalid, `--seal-config` repair; `--enable-aim` не лечит invalid | `src/integrity.rs`, `src/config.rs`, `tests/cli.rs`, `tests/release_manifest.rs`; manual tamper test |
| Гонки CLI/трей | mutating CLI exit 3 при running instance; Control Center save; live reload safe subset; restart-only keys перечислены | `src/main.rs:another_instance_running`, `runner::maybe_reload_config`, live-reload smoke в QA |
| Aim safety | v8/CAP гейт для aim+recoil, F2 — общий kill switch, recoil-only корректен, pause fail-closed, startup retry, R=report/C=reconnect | `runner.rs`, `aim_runtime.rs`, aim_runtime tests |
| Aim числа/геометрия | ±512 clamp+счётчик насыщения (без integer carry), FOV-first, center от фактического кадра, negative recoil clamp, display reopen | `aim.rs`, `aim_runtime.rs`, тесты |
| UX | Control Center (36 полей, status, validation, save через клон), onboarding v2, Aim/Recoil/Preview/Reconnect трей, галочки, aim/F2 status | `control_center.rs` (8 unit + live test), `tray.rs`, `terminal_panel.rs` |
| Aim Calibration | `--aim-bench` (p50/p95/p99), `--aim-preview BMP` (frame+FOV/bbox / HSV mask), tray B → reports + open | `aim_bench.rs`, `aim_runtime::save_preview`, QA-4.1.0 |
| Наблюдаемость | report_snapshot реальные frame_health/quality + `aim`; PUPUE_CAPTURE содержит `aim`; health test | `runner.rs`, `capture_report_json` |
| Release/поставка | schema 2 manifest на 7 файлов, MSI rehash после Authenticode, обязательный install sidecar/manifest, GPL notice files, CI all branches + fmt/clippy release, version 4.1.0 | scripts/workflows, `tests/release_manifest.rs`; QA smoke |
| Docs/QA | README RU/EN, CHANGELOG, AIMBOT, ARCHITECTURE, STATUS, SECURITY, RELEASE-SECURITY, SUPPORT, PERFORMANCE, PRIVACY; QA-4.1.0 с hardware matrix | current docs |
| Осознанно не сделано | true single-capture/zero-alloc pipeline; tracking/hysteresis/multi-range HSV; full GUI/graphs; Authenticode с реальным сертификатом; hardware v8 flash/aim/soak; USB Host Shield GPL-2.0-only legal review | `STATUS.md`, `QA-4.1.0.md` |

Особо: старые находки F-01..F-08/A-01..A-07 уже были закрыты в 4.0.0 или остаются вне объёма. В 4.1.0 новые находки аудита закрыты: seal не покрывал aim; save/`--enable-aim` self-heal; recoil bypass; capture не переоткрывался; FOV считался от запрошенного размера; hard-coded health zeros; signed MSI hash order; manifest не покрывал MSI/ZIP; GPL notices не были в поставке. Открытым остаётся USB Host Shield GPL-2.0-only compatibility (legal review), реальное железо и long-term perf/aim enhancements.

---

# Pupue — аудит и приоритизированные варианты улучшения

> Полный текст независимого аудита ниже относится к baseline-коммиту `cdf793e` (Pupue 3.1.11 на Python/C++). Сначала — краткий статус того, что уже изменено в Pupue 4.0.0, затем исходные находки с доказательствами и критериями приёмки. Статус проекта — в [STATUS.md](STATUS.md), архитектура — в [ARCHITECTURE.md](ARCHITECTURE.md).

## Обновление статуса — 22.12.2026

| ID | Текущий статус | Изменение / подтверждение |
|---|---|---|
| F-03 refresh > TTL/3 | **Исправлено** | `simple::ColorTracker::refresh_window`: `min(ttl/3, ttl/2)` с 20 мс floor; тест на TTL 50–5000 мс; firmware сохраняет edge-latch при истечении TTL. Непрерывный цвет не даёт второго клика. |
| F-04 малые hold-интервалы | **Исправлено** | Firmware: `minClickIntervalMs()` = `(clkDelayMax-1)+(clkHoldMax-1)+25`; `jitteredInterval()` не опускается ниже floor; `CMD_SET_GATE` поднимает interval до floor; `requestClick()` при отказе инкрементит `trgBlocked`, принятые — `trgClicks` (STATS[25..28]); валидатор предупреждает с тем же lifecycle. |
| F-05 EEPROM не хранит pause% | **Исправлено** | Firmware EEPROM v3: pause byte, commit/CRC, миграция v1/v2, generation; STATS[35] парсится клиентом (`StatsFrame.pause_pct`). |
| F-08 unpin оставляет trusted bit | **Исправлено** | `learnedMask` отделён от pin; `setPinnedLen(0)` снимает pin-only trust и обнуляет голоса старой длины. |
| A-01 nonce commit до PONG | **Исправлено** | `Codec::ping_packet` не меняет nonce; `handshake_timeout` коммитит его только после всех проверок PONG; регрессионный тест. |
| A-03 pause в STATS | **Исправлено** | `pause_pct: Option<u8>` из байта 35, сериализуется в JSON статистики. |
| F-07 clean checkout / source CLI | **Исправлено** | 249 герметичных Rust-теста; `--usb-info`/`--licenses` работают из source fallback; `scripts/stage_firmware_update.py` собирает проверенный bundle (5 ассетов, manifest SHA-256 `35edbc57…`) в `assets/firmware_update`; он вшит в единственный exe и распаковывается в AppData; `selftest --deep` → Firmware bundle OK. |
| A-05/A-07 и прочие | **Не исправлено** | Вне выбранного объёма; см. полный аудит ниже. |

Выбранные пункты 1,3,4,5,9–14,16–20 реализованы: TTL-safe refresh; unpin trust; EEPROM v3; nonce-after-PONG; `FramePacer`/`CaptureMonitor` в рантайме; без аллокаций в hot path; waitable timer + QPC + p50/p95/p99; reconnect с ожиданием отпускания гейта; watchdog 2 с с CMD_TRIGGER_STOP; graceful shutdown по Ctrl/Break/close/logoff; redaction + native DACL + wipe; Ed25519-подпись манифеста и безопасный I/O; `--selftest --deep`, `--doctor --json`, `--support-bundle`, честный `BundleStatus` и блокировка `--flash`. Трей-режим заменил TUI.

Подробный отчёт о проверках — в [STATUS.md](STATUS.md), ключ/подпись — в [RELEASE-SECURITY.md](RELEASE-SECURITY.md).

## Что уже учтено в Pupue 4.0.0

- **F-01, F-02, F-06** — исправлены в Rust-хосте: DPAPI-режим переживает fallback на `.bak`, PC-гейт перепроверяется после захвата, DPI awareness v2 включён.
- **F-03, F-04, F-05, F-08, A-01, A-03** — исправлены в прошивке и клиенте: refresh ≤ TTL/2 с 20 мс floor, нижняя граница hold-интервала по worst-case lifecycle и счётчики принятых/отклонённых кликов, EEPROM v3 с pause%, снятие pin-trust при unpin, nonce только после PONG, pause% в STATS.
- **F-07** — закрыт: 249 герметичных Rust-теста; `--usb-info`/`--licenses` работают из source fallback; `scripts/stage_firmware_update.py` собирает проверенный bundle (5 ассетов, manifest SHA-256 `35edbc57…`) в `assets/firmware_update`; он вшит в единственный exe и распаковывается в AppData; `selftest --deep` → Firmware bundle OK.
- **A-02** — лог пишется в `%LOCALAPPDATA%\Pupue`, не в `_MEIPASS`; в release-сборке паника дописывает время и backtrace в `%LOCALAPPDATA%\Pupue\crash.log`.
- **A-05, A-07 и прочие** — вне выбранного объёма; см. полный аудит ниже.

Оставшиеся направления (не входит в 4.0.0): полный паритет journal/health/trend/графики, графический редактор настроек, аппаратные soak/бенчмарки, Authenticode для PE (CI поддерживает сертификат владельца), C++ safety-harness. Реальный флэш и живой probe проверены 23.12.2026.

---
# Приложение. Полный текст независимого аудита (baseline cdf793e)

Baseline: commit `cdf793e` (`baseline: Pupue 3.1.11 before Rust rewrite`), working tree at audit start was clean. Scope: `README.md`, `V2.md`, `V3.md`, `V25.md`, `V25-HARDWARE.md`, `V25-TESTS.md`, `pupue.py`, `core/`, `firmware/src/`, protocol codec, tests and generated fixtures. I did not modify source; this is the only file I wrote. Parallel Rust drafts under `docs/engineering/` and `src/` were read only for awareness, not used as evidence below.

## Verdict

The shipped board-side trigger design is thoughtful (TTL, nonce grace, physical-button arbitration, EEPROM CRC, multiple STOP paths). The highest-value work is not a rewrite feature: it is closing fail-open edges where a fallback, a short timing value, or a keyboard gate can produce a click/state that the operator did not ask for, and keeping secrets protected when recovery paths run. The Rust port should make those invariants hard to violate by construction, not copy the Python control flow.

Baseline checks actually run on this machine:

| Check | Result |
|---|---|
| `python -B _functest.py --quiet` | **FAILED**, 2525/2526 passed. `tests.test_v3` raised `FirmwareUpdateError` because `build/firmware_update/manifest.json` is absent (full traceback in session log). |
| `python -B -m tests.run_all --quiet --integration tests.test_firmware_contract tests.test_winusb` | 319/319 passed. |
| `python -B pupue.py --usb-info` | Exit 1: `The verified Leonardo update manifest could not be read.` |
| `dist/pupue.exe --usb-info` | Exit 0; frozen EXE has its own bundled assets. |
| `python -B tests/run_firmware_safety.py --duration 0` | Exit 1: no `cl`, `clang++`, or `g++` on PATH; the actual C++ firmware harness was not executed during this audit. |
| Targeted repros | DPAPI downgrade, keyboard-gate post-release `True`, DPI awareness value, TTL arithmetic (details below). |

## Priority findings

### F-01 — A corrupt primary profile can silently rewrite the DPAPI key in cleartext (High / S–M)

**Area:** privacy, recovery, configuration. **Impact:** the user upgrades from plaintext to DPAPI (`protect_profile`), a crash or bad edit corrupts the primary, Pupue falls back to the protected `.bak`, and a later ordinary save writes `auth_key` back in clear — defeating the protection the product documents (V25.md:53,64; V3.md:77).

**Evidence:** protection is inferred from the *previous on-disk bytes*, not from the loaded configuration: `core/config.py:493-494` (`_is_protected`), `core/config.py:816-825` (`Config.save`: decode error sets `previous = None`, then `_encode_config(self.data, _is_protected(previous))`), `core/config.py:497-502` (only `protected=True` encrypts). `core/config.py:847-860` loads a protected backup with `source_ok=False`; `pupue.py:305-314` switches that session to capture-only. The editor blocks writes via `core/ui/dashboard.py:230-231`, but `core/simple.py:566-590` (diagnostic zone arrow then `_commit_zone`) still calls `cfg.save()` after `_shift_zone`. The same loss-of-mode happens whenever the previous file cannot be decoded, even if the in-memory profile came from a protected source.

**Confirmed reproduction (temp dir, DPAPI on this Windows account):** seal and `protect_profile` -> primary contains `auth_key_protected`, no `auth_key` -> overwrite primary with `{broken` -> `config.load()` succeeds from `.bak` with `source_ok=False` -> `cfg.save()` -> resulting primary has `auth_key_protected=False`, `auth_key=True` (cleartext).

**Action:** make protection a property of the loaded profile (`Protection::Dpapi`) and not of whether the previous bytes happened to parse. If protection is unknown (unreadable previous) fail closed: refuse ordinary saves in restricted mode, or preserve the prior protection. Only explicit repair/migration may change protection state. In Rust, encode this as two distinct types or a required capability on `save()`.

**Acceptance:** (1) automated regression reproduces protected -> corrupt primary -> load -> save and asserts the file still has only `auth_key_protected`; (2) a restricted/capture-only session rejects zone/config writes without an explicit repair; (3) no code path can encode a protected profile without an explicit `Protection::Clear` choice; (4) a test confirms the plaintext key never appears in a saved file or log.

### F-02 — Keyboard gate can send `colour present` after the key was released (High / M)

**Area:** safety / session state. **Impact:** for a keyboard gate (`lalt`, `rctrl`, etc.) the board is explicitly told `gate_required=false` because it cannot see the keyboard (`core/simple.py:303-315`, `firmware/src/main.cpp:1569-1571`). If the key is released while `grab()`/detection is in flight, the tick still sends `trigger_state(True)` at `core/simple.py:384-392`; the next tick only then sends `False`. The board may schedule a click in that window (`firmware/src/main.cpp:765-773, 831-872`). Mouse gates are enforced on the board and do not have this specific race.

**Evidence and repro:** the PC gate is checked only once at the top of `_capture_tick` (`core/simple.py:295-298`), before capture (`:333-366`) and reporting (`:384-392`). Existing coverage (`tests/test_simple.py:169-181`) holds/release the key between ticks, never during a grab. Deterministic fake: start with `lalt` down, have `FakeCapture.grab()` remove `lalt`, run one `tr.tick()`; after the key is up, `link.trigger_states == [(True, 300, False)]` and the last `set_gate` call has `gate_required=False`.

**Action:** re-read the PC gate after detection and immediately before any `present=True` write; if the key was observed up at any point in the frame, send `False` and do not re-arm a state. Treat the gate as a sampled lease with a bounded max latency and expose that bound in diagnostics. In Rust, a single-owner state machine should pass a gate snapshot captured with the frame; a stale snapshot must not authorise `Present`.

**Acceptance:** deterministic test with capture-time release produces zero `trigger_state(True)` calls after the release, and a simulated board with `gate_required=false` records no click after that point. Also cover hold-mode release during a pending delay/hold and publish the worst-case one-frame latency in docs.

### F-03 — Short but legal TTLs expire between refreshes and can re-fire edge mode on one continuous colour (High / S)

**Area:** safety / trigger semantics, config compatibility. **Impact:** `trigger_ttl_ms` is accepted from 50 ms (`core/config.py:231, 764-769`), but the refresh floor is 50 ms (`core/simple.py:40`: `STATE_REFRESH_DIVISOR = 3000.0`; `:646-649`: `refresh = max(0.05, ttl / 3000)`). At TTL 50 ms the next refresh is exactly one TTL after the first; at 75 ms it is two thirds of TTL. Any loop jitter lets the board treat colour as absent. In edge mode `triggerTick()` clears `trgWasPresent` whenever `boardInputAllowed()` is false (`firmware/src/main.cpp:835-841`), so the next refresh looks like a new appearance and can click again for the same uninterrupted colour; hold mode loses/restarts rhythm instead.

**Evidence:** arithmetic from the code: TTL 50 -> refresh 0.050 s (ratio 1.0); TTL 75 -> 0.050 s (0.67); TTL 300 -> 0.100 s (0.33). Firmware expiry is `(now - trgColorMs) <= trgTtlMs` (`firmware/src/main.cpp:770-773`); refresh path `core/simple.py:648-663` uses the tick timestamp taken before the write. The docstring claims ~TTL/3 (`core/simple.py:640`). No test sweeps every legal TTL.

**Action:** choose refresh from `ttl / 3` with no floor above that; if the loop period cannot meet it, reject/clamp the TTL to a safe minimum (>=150 ms) and tell the user. Compute the deadline from a monotonic send-completion time and target <= TTL/3. In Rust, make the invariant explicit (`refresh <= ttl / 3`) and check it in construction.

**Acceptance:** property test over every allowed TTL and jittered tick schedule: while the colour remains present, board expiry never occurs and edge mode records exactly one click; refresh ratio is <=1/3 for all accepted TTLs; a deliberate 2x scheduler delay still does not create a second click.

### F-04 — Hold intervals below the click lifecycle are accepted but repeats are silently dropped (Medium / M)

**Area:** timing / protocol/board contract. **Impact:** the UI/config allow `hold_click_interval_ms` from 0 to 60000 (`core/config.py:249`; editor help `core/ui/editor.py:82`). Client code rewrites a valid 0 to 150 ms (`core/simple.py:310`, truthiness `or 150`). Firmware clamps anything below 25 ms (`firmware/src/main.cpp:1572-1576`) and comments that the knob cannot lie, but a click takes delay + hold + cooldown: with defaults a click can occupy up to roughly 2 + 24 + 25 = 51 ms before the next can be accepted (configured bounds 3 + 25 + 25 = 53 ms). `triggerTick()` sets `trgNextAtMs = now + interval` before calling `requestClick()` (`:844-859`), and `requestClick()` silently returns when a click is pending/holding/in cooldown (`:814-828`). `rateAllows()` has already consumed its token (`:787-796`). Example: configuring 30 ms can yield a ~60 ms cadence with missing repeats; at 25 ms the request can miss while still holding/within cooldown.

**Evidence:** `firmware/src/main.cpp:814-828, 844-859, 787-796, 1572-1576, 1628-1647`; client coercion `core/simple.py:310-311`; allowed range `core/config.py:249-227`; only `rateAllows` has a blocked counter, while `requestClick` drops are unaccounted (`trgBlocked` is not incremented there).

**Action:** have `requestClick` return whether it accepted and a next-free timestamp; advance the schedule only on acceptance or schedule at `max(desired, release+cooldown)`; count every refusal by reason in `trgBlocked`/diagnostics. Either validate/clamp the effective minimum in client and editor (with a visible warning) or implement an explicit phase-correct scheduler. Preserve the user's 0 value as a validation error rather than silently changing it to 150.

**Acceptance:** deterministic firmware clock/RNG tests at 25, 30, 50, 75 and 103 ms assert actual press count and minimum spacing against the documented effective range; no silent loss without a counter; setting 0 either means a documented fallback with warning or is rejected. Add a client test for the 0 mapping.

### F-05 — `CMD_SAVE` / EEPROM does not persist the pause chance (Medium / M)

**Area:** config persistence / board contract. **Impact:** `click_pause_chance` is pushed live in `CMD_SET_GATE` (payload byte 9 -> `trgPausePct`, `firmware/src/main.cpp:1583-1584`), and stats report it at byte 35 (`:1288`). After `CMD_SAVE` (documented as persisting the current policy/timing at `firmware/src/main.cpp:34`; client `core/codec.py:422-424`), a reboot/`CMD_LOAD` restores timing, gate, hold mode, jitter, cap, TTL and pin length, but pause chance silently returns to 0. Note: current Python callers never invoke `save_policy`/`load_policy` (only definitions and tests exist), so today this is a latent contract defect; it becomes live as soon as persistence is wired or the Rust port implements it. If persistence is not intended, remove CMD_SAVE/CMD_LOAD from the supported contract instead. There is no room in the current 21-byte record: `buf[14]` is the high byte of TTL, and `applyPolicy()` never sets `trgPausePct` (`firmware/src/main.cpp:1113-1128`, `1150-1168`).

**Evidence:** `savePolicyToEeprom()` at `:1150-1168` writes bytes 0-18 only; `applyPolicy()` at `:1113-1128`; `EE_VERSION` remains 2 at `:936-944`; tests `tests/firmware_safety.cpp:249-312` never set or assert pause on round-trip.

**Action:** add a versioned field (bump `EE_VERSION`, keep v1/v2 readers) and a migration default of 0%; round-trip all `CMD_SET_GATE` fields. Also expose the persisted pause in stats parsing and diagnostics so the user can see that it survived.

**Acceptance:** save/load tests for pause_pct 0, 37 and 100 plus every other policy field; interrupted-write/power-loss tests still keep the previous valid slot; old v2 records load with pause 0%; `parse_stats_frame` exposes the reported pause and a client test checks it.

### F-06 — DPI fallback order leaves the process system-aware, not per-monitor aware (Medium / S–M)

**Area:** Windows capture geometry. **Impact:** the capture box is computed in physical pixels (`core/screen.py:288-307, 358-381`), but on mixed-DPI desktops Windows virtualises coordinates for a system-aware process. The code calls `SetProcessDPIAware()` first (`:46`), which fixes awareness at system-aware; the later `SetProcessDpiAwareness(2)` (`:51-57`) returns `E_ACCESSDENIED`, and that result is treated as success. The function name/docstring is therefore inaccurate, and a secondary display with 125–200% scaling can get a wrongly located/sized capture box (the exact failure the trigger must avoid).

**Confirmed on this machine:** after `import core.screen`, `shcore.GetProcessDpiAwareness` returned `1` (system-aware), not `2` (per-monitor).

**Action:** set per-monitor awareness once, before any window/console handle is created, using `SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)` (or a manifest), with the old APIs only as fallbacks when the new call is unavailable. Do not call the system-aware API first. Verify and record the effective awareness in diagnostics. In Rust use the `windows`/`windows-sys` wrapper at the top of `main`, with a platform test hook.

**Acceptance:** measured process awareness is 2 (per-monitor) on supported Windows; a mixed-DPI/multi-monitor test or documented QA matrix asserts the zone rectangle is inside the selected monitor and the sampled pixels match a screenshot/reference; diagnostics/doctor show DPI awareness and selected monitor geometry.

### F-07 — A clean checkout cannot run the documented offline suite or source `--usb-info` (Medium / S)

**Area:** test/release reproducibility, developer UX. **Impact:** the only documented local Python checks (`README.md:319-325`) depend on gitignored `build/` (`.gitignore:26`), specifically `build/firmware_update/manifest.json`; `V3.md:7` explains that this path is an NTFS junction to `S:\Pupue\build` on the author's machine. On a fresh checkout without that drive: `python -B _functest.py --quiet` fails 1 check out of 2526 inside `tests.test_v3` at `tests/test_v3.py:71` -> `fw.show_usb` -> `core/firmware_update.py:159-177`; `python -B pupue.py --usb-info` also exits 1 even though README.md:9 advertises it as working without a board. The frozen `dist/pupue.exe` still works because it bundles its own assets.

**Evidence:** `tests/test_v3.py:66-74`; `core/firmware_update.py:159-177, 480-486`; `core/firmware_update.py:28` pins `_MANIFEST_SHA256`; `README.md:317-325`; `V3.md:5-7`; `.gitignore:25-27`.

**Action:** make the test fixture hermetic: check in the small manifest/asset fixture (or generate it in a documented bootstrap step) and let `test_v3` use it; alternatively skip with a clear prerequisite marker, never a raw `FileNotFoundError`. Replace machine-specific `S:` setup instructions with a clean-clone path. Make the Rust suite's baseline tests independent of personal drives and ignored directories.

**Acceptance:** on a clean checkout with no `build/` and no `S:` drive, one documented command either proves all offline checks pass or visibly skips an explicitly optional hardware/firmware integration check with a reason; `python -B pupue.py --usb-info` from source either works from a checked-in fixture or prints a precise missing-fixture remedy; CI runs the same command.

### F-08 — Returning report length to auto keeps the old pin trusted (Medium / S)

**Area:** report parser / mouse safety. **Impact:** `setPinnedLen(0)` sets `pinnedLen = 0` but never clears the old bit from `trustedMask` (`firmware/src/hidmouserptparser.cpp:95-103`). The pin path adds `trustedMask |= 1 << pinnedLen` without the learner's two-within-200ms check (`:99-102`). After pinning a length then choosing auto, that length remains permanently trusted; `trustedLength()` can keep selecting it (`:105-125`), and a lone frame of that length will be forwarded (`:134-162`) instead of requiring a fresh pointer stream. On receivers that also emit periodic status frames, this reintroduces the class of stray cursor/button reports the learner exists to filter. Auto is only truly re-learned after a mouse disconnect/`resetLearner()` (which preserves a pin but clears trust) or a diagnostic reset.

**Action:** define `setPinnedLen(0)` semantics explicitly: remove the last pin-only trust bit unless that length independently qualified from repeated frames; reset its learner votes so auto re-earns trust. Add a state transition test (learn 4 -> pin 8 -> unpin -> lone 8 -> must be dropped; a fresh 4 stream must be learned/selected). Update HEALTH.md and the settings help to match. In Rust model trusted lengths as a map with per-length evidence and a pinned `Option<Len>` that cannot outlive its evidence.

**Acceptance:** the harness tests above pass; existing `tests/firmware_safety.cpp:373-378` expectations remain unless intentionally changed; diagnostics distinguish pin-trusted from learned-trusted. No test relies on implicit persistence of a cleared pin.

## Additional evidence-backed improvements

| ID / Sev / Effort | Finding and evidence | Action / acceptance |
|---|---|---|
| A-01 Medium / M | **Nonce commits before the handshake is proven.** `RawHidLink.handshake()` calls `codec.ping()` before acquiring `_lock`; `Codec.ping()` immediately overwrites `self.nonce` (`core/hidlink.py:318-325`; `core/codec.py:443-448`). On failed handshake the old nonce is lost, so later frames cannot authenticate; concurrent writers would also race. Today all callers appear serialized and close the link after failure, which limits reach, but the API is unsafe for a multi-threaded Rust design. | Return a proposed nonce from `ping()` and install it only after validated PONG/first authenticated frame; test `handshake(tries=1, timeout=short)` leaves the previous nonce unchanged; use a single-owner HID actor in Rust. |
| A-02 Medium / S | **Log fallback points to ephemeral PyInstaller `_MEIPASS`.** `core/paths.py:25-33, 123-130`: when the app directory is not writable, `log_path()` returns `bundle_dir()/name`; in one-file builds that is a temp extraction dir removed at exit, so `log_to_file=true` logs vanish. | Fall back to `%LOCALAPPDATA%/Pupue/...`; test with a read-only app dir; show the actual resolved log path in doctor. |
| A-03 Low / S | **Pause telemetry sent but not parsed.** Firmware writes `trgPausePct` at stats byte 35 (`firmware/src/main.cpp:1288`); `parse_stats_frame()` stops at `nonce_xor` and never reads byte 35 (`core/codec.py:658-712`). Users/diagnostics cannot confirm the effective pause policy, and F-05 is invisible. | Add `trigger_pause_pct` to parse output, client diagnostics/report schema and tests with byte 35 boundaries. |
| A-04 Low / S | **Missing explicit `--config` is reported as a seal failure.** `core/config.py:847-853` suppresses the warning when the primary is `FileNotFoundError`; `pupue.py:305-314, 372-382` then reports capture-only/unverified and may try to repair. A typo path gets a misleading message and an unnecessary recovery path. | Distinguish `Missing(path)` from `Corrupt(path)` and `ProtectedByAnotherUser`; print the exact missing path and exit/usage error before recovery; test typo path. |
| A-05 Medium / M | **Firmware behaviour is tested through a Python mirror, and the real C++ harness is not in the default runner.** `tests/test_firmware_model.py:1-17` is a handwritten model; `tests/run_all.py:69` adds only Windows USB + contract checks as integration; `tests/run_firmware_safety.py` needs a C++ compiler (not available here, exit 1). The default suite can therefore stay green while the C++ diverges. | For Rust: generated protocol schema + shared golden vectors consumed by Rust, Python and the C++ harness; run a deterministic virtual-clock model of the trigger and property tests in CI; require `run_firmware_safety` in the with-toolchain CI lane. |
| A-06 Low / S | **`set_pinned_len` cannot represent untrust.** Related to F-08; `applyPolicy()` blindly calls `Mou.setPinnedLen(buf[15])` on EEPROM load (`firmware/src/main.cpp:1127`) and `CMD_SET_GATE` calls it before checking arm (`:1585-1588`), so stale trust has multiple entry points. | Centralise policy application in one transition function taking a validated snapshot; ensure all entries follow the same cleanup and are covered by one test table. |
| A-07 Low / S | **Privileged recovery depends on PowerShell 5.1 path and external signature script; errors are discarded** (`core/recovery.py:140-146`, `stdout/stderr=DEVNULL`). Fine for the current machine, but debugging a failed verification is opaque. | Capture stderr into an internal error code (not the user's report) and surface a stable failure reason; test missing PowerShell/locked-down policy. |

## Quick wins vs larger bets

| Horizon | Work | Why now |
|---|---|---|
| Quick wins (<=1 day each) | F-03 TTL formula + jitter test; F-04 reject `or 150` and use `requestClick` result; F-08 clear old pin trust; A-02 log fallback; A-03 parse pause; F-06 DPI call order; F-07 fixture/skip; F-01 fail-closed on unreadable previous (full protection-model refactor can follow). | Each closes a concrete regression with a small, testable diff; no UI redesign required. |
| Medium (2–4 days) | F-02 post-detect gate check + deterministic race tests; F-05 EEPROM v3 field + migration; A-01 nonce ownership; A-05 shared golden vectors and virtual-clock trigger model. | These change state-machine/contract boundaries and need focused regression coverage. |
| Larger bets (1–3 weeks) | Single-owner HID actor with typed `Session`/`Nonce`/`Armed` states; config/secrets transaction type that can never forget DPAPI mode; shared firmware/client protocol schema and generated vectors; Windows platform abstraction (DPI, HID, DPAPI, mutex, monotonic clock) with fault-injection fakes; DPI-aware multi-monitor capture QA matrix; observability/report schema with gate/TTL/handshake counters. | These prevent recurrence of F-01/F-02/F-06/F-08 and make parity tests meaningful in Rust; do not block first runnable port. |

## Recommended roadmap

1. **Phase 0 — freeze the contract (today).** Commit fixture approach for F-07; add golden protocol vectors and a table of allowed config values/refresh invariants; record baseline artifact facts (`dist/pupue.exe` = 25,827,504 bytes; start-up mode, hardware test results remain documentary-only). No source changes in this audit.
2. **Phase 1 — safety/privacy parity gate for Rust (before calling the port equivalent).** Port/fix F-01, F-02, F-03, F-04, F-05, F-06, F-08; run the deterministic tests from each finding; keep Python and Rust byte-for-byte compatible for protocol commands. Do not port the `Config.save` inference or mutable `Codec.nonce` patterns.
3. **Phase 2 — architecture.** Replace shared `RawHidLink` + locks with a single-owner I/O task/actor: bounded command queue, coalesced stats/state updates, priority bypass for STOP/PING, explicit request generations and a single owner of nonce/seq/arm state. Make config writes transactional and protection-typed. Add a typed error enum and structured event codes.
4. **Phase 3 — release evidence and UX.** Hermetic CI on clean Windows; mixed-DPI and hardware-lab checks (keyboard gate release, TTL boundaries, pause round-trip, auto-unpin); report actual binary size/startup/RSS/CPU on the same PC; surface effective settings and capture-only state in the dashboard. Target single self-contained EXE; use measurements rather than assumptions about Python vs Rust size.

## Rust-specific design opportunities (evidence-backed)

- **Ownership/typestate instead of shared mutable protocol state.** The Python code has one `Codec` with mutable `seq`, `nonce`, and an `RLock`; handshake updates `nonce` before PONG is validated (A-01; F-01 is the config analogue). Represent `Disconnected -> Probing -> Confirmed { nonce, seq_window }`; make encode functions take `&Session`/`SessionId`; make `ArmGuard` a capability that must exist before `trigger_state(true)`. This converts races into compile-time errors and eliminates the `_write` lock coupling between stats, noise, STOP and state.
- **One owner for HID, explicit priority semantics.** `confirm_stop`, `poll_stats`, `read_stats`, `collect_diag`, noise and trigger all re-enter `RawHidLink._lock` in different modes (`core/hidlink.py:420-533, 637-698`; `core/simple.py` calls many). A Rust actor with `Stop` as a preemptive message and bounded queues removes lock-order/timeout surprises and gives a place to measure STOP-to-confirmed latency. Port the current reconnect/backoff behavior explicitly, not by copying broad exception handling.
- **Protocol schema and fixtures as data.** Duplicated mixers, MACs, payload offsets and magic numbers exist in Python (`core/codec.py`), firmware (`firmware/src/main.cpp:365-469, 1383-1614`) and test mirrors (`tests/test_firmware_model.py`, `tests/test_firmware_contract.py`). Generate Rust payload codecs/tests and the C++/Python contract vectors from one manifest. Add property tests for lengths 0..64, seq wrap/replay window, nonce grace/expiry, and every capability-gated command. Keep PING plaintext but make the handshake state explicit.
- **Typed errors and fail-closed parsing.** The Python code leans on broad `except Exception` around HID (`core/hidlink.py:529-533, 575-578`) and `except (OSError, ValueError, ...)` in many CLI branches; a corrupt profile falling back to default is intended, but F-01 shows the state transition is not encoded. Use `thiserror`/enum errors with categories (transport, protocol, verification, persistence), preserve the exact cause for logs, and mark recovery fallbacks explicitly. Do not silently turn `ValueError`/decode errors into a writable clear profile.
- **Windows bindings.** Put `SetProcessDpiAwarenessContext` before any window and use `GetProcessDpiAwareness` in diagnostics (F-06); use one monotonic clock abstraction (`QueryPerformanceCounter`/`GetTickCount64` semantics) so virtual-clock tests can exercise TTL and pacing; wrap DPAPI, mutex, HID enumeration and sleep handling behind traits. The existing `core/wintimer.py` and `core/screen.py` ctypes calls are natural for a safe platform module. Keep user-profile paths based on `%LOCALAPPDATA%`, never `_MEIPASS` (A-02).
- **Concurrency without the GIL does not mean extra threads are free.** Only one thread should touch HID; capture, display probing, report saving, journaling and terminal rendering can remain separate with immutable snapshots and channels. The Python design already avoids sharing HID across threads via locks, but its state is still mutable across the tick, writer, health and journal roles. In Rust use `Arc<Atomic...>` only for scalar counters; put policy and state in the owner task. Add a paused-time/loom-style test for STOP racing `grab()` and state reporting.
- **Single EXE / binary size is a measurable benefit, not the primary justification.** Baseline `dist/pupue.exe` is 25,827,504 bytes (PyInstaller one-file; `.gitignore:25-27`, `pupue.spec`). A Rust release removes the embedded CPython/numpy/mss stack and can ship as one binary; set and record budgets (artifact size, cold start, steady RSS, CPU, capture cadence) on the same Windows PC and same profile. Do not promise a number until measured. A 60 FPS 5x10 capture and a ~100 Hz HID loop do not inherently need Rust speed; safety, typed invariants, deterministic tests and install footprint are the stronger gains.
- **Observability as a product feature.** Keep an allow-listed structured event stream (no frames, titles, coordinates, keys) with: state/arm transitions and reason, nonce/session epoch (not the nonce secret), handshake outcome, last STOP result and latency, effective TTL/refresh, effective pause/pin/gate, real click counts vs blocked reasons (including `requestClick` drops from F-04), reconnect/backoff phase. Add schema-versioned report fixtures and golden reports. This closes the current blind spots: `trgPausePct` unparsed (A-03), silent timing drops (F-04), and failed C++ harness not visible in the default suite (A-05).

## Scope limits

- No source edits were made by this audit; `docs/engineering/` and `src/` were being added by parallel work during the audit and may change after commit `cdf793e`. Findings cite the baseline Python/C++ tree.
- No physical board or receiver was available here, and no C++ compiler was on PATH, so hardware-dependent claims are from code/tests, not a fresh board run. The DPAPI, DPI, TTL arithmetic, keyboard-gate race and missing-fixture observations were reproduced locally; the remaining C++ timing/pin/EEPROM findings are static-code findings with explicit deterministic acceptance tests proposed above.
- Existing hardware claims in README/V3/V25-TESTS are documentary evidence from the author's runs; they were not treated as proof for a clean checkout or for this machine. The failing offline check is a reproducibility defect of the snapshot, not a claim that the shipped frozen EXE is broken.
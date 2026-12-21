# legacy/python-3.1.11.zip

Замороженная исходная версия Pupue 3.1.11 (Python 3.10, PyInstaller) до Rust-переписывания.

В архиве: `pupue.py`, `simple_trigger.py`, `_functest.py`, `core/` (весь Python-хост), `tests/`, `tools/`, `pupue.spec`, `build_exe.ps1`, `requirements*.txt`.

Архив **не участвует** в сборке, тестах или работе Rust-приложения и нужен только для сверки поведения и истории. Полная история — git-тег `python-3.1.11-baseline`.

Проверенный на момент архивации baseline: `python -B _functest.py --quiet` → 2525/2526 (падение `tests.test_v3` из-за отсутствующего gitignored `build/firmware_update/manifest.json`); изолированные модульные проверки ядра — 387/387.

Старые release-заметки и отчёты: [../docs/history/](../docs/history/).

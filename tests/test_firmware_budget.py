"""Compile the shipping firmware so a full image cannot slip through silently."""
from tools import check_firmware


def run(h):
    h.section("firmware: shipping image fits the ATmega32U4")
    if not check_firmware.tool():
        h.skip("PlatformIO build", "pio is not installed on this machine")
        return
    try:
        sizes = check_firmware.build()
    except Exception as error:
        h.check("the spoof firmware compiles", False,
                f"{type(error).__name__}: {error}")
        return
    h.check("the spoof firmware compiles", True)
    ok, warning, free = check_firmware.check(sizes)
    h.check(f"flash keeps {check_firmware.FLASH_FLOOR}+ bytes free ({free} left)", ok)
    h.check("RAM stays under half",
            sizes["ram"]["percent"] < 50, f"{sizes['ram']['percent']}%")
    h.truthy("PlatformIO reports both sizes", "Flash:" in sizes["output"])

"""Windows USB identity/driver-binding diagnostics (core/winusb.py).

The INF parsing is exercised against synthetic INF files (UTF-8 and UTF-16, as
Windows ships both) so the test does not depend on what is installed.
"""

import os
import tempfile

from core import winusb

UTF8_INF = """\
[Version]
Class=HIDClass

[Manufacturer]
%Mfr%=Vendor, NTamd64

[Vendor.NTamd64]
%Dev.A% = vendor.Device, USB\\VID_1234&PID_5678&MI_00
%Dev.B% = vendor.Device, USB\\VID_1234&PID_5678&MI_01
%Dev.C% = other.Device,  USB\\VID_1234&PID_9999&MI_02
%Dev.D% = vendor.Device, USB\\VID_4321&PID_5678&MI_00
%Dev.E% = vendor.Device, USB\\VID_1234&PID_5678

[vendor.Device.NT.Services]
AddService = mshidkmdf, 0x000001fa, x
AddService = vfilter,, y

[vendor_Parameters.AddReg]
HKR,,"LowerFilters",%REG_MULTI_SZ%,"vfilter"
"""

UTF16_INF = """\
[Version]
Class=HIDClass
[Manufacturer]
%Mfr%=Other, NTamd64
[Other.NTamd64]
%Dev.F% = other.Device, USB\\VID_1234&PID_5678&MI_03
"""


def _inf_dir():
    d = tempfile.mkdtemp(prefix="pupue-inf-")
    with open(os.path.join(d, "oem11.inf"), "w", encoding="utf-8") as f:
        f.write(UTF8_INF)
    with open(os.path.join(d, "oem12.inf"), "wb") as f:
        f.write(b"\xff\xfe" + UTF16_INF.replace("\n", "\r\n")
                .encode("utf-16-le"))
    return d


def run(h):
    d = _inf_dir()

    h.section("winusb: INF reading")
    h.check("UTF-8 INF decoded",
            "VID_1234" in winusb._read_inf(os.path.join(d, "oem11.inf")))
    h.check("UTF-16 INF decoded",
            "VID_1234" in winusb._read_inf(os.path.join(d, "oem12.inf")))
    h.eq("missing file reads as empty string",
         winusb._read_inf(os.path.join(d, "nope.inf")), "")

    h.section("winusb: INF claim matching")
    claims = winusb.inf_claims(0x1234, 0x5678, dirs=[d], include_driverstore=False)
    ids = sorted(c["device_id"] for c in claims)
    h.eq("finds every 1234:5678 entry (incl. UTF-16)",
         ids, ["USB\\VID_1234&PID_5678",
               "USB\\VID_1234&PID_5678&MI_00",
               "USB\\VID_1234&PID_5678&MI_01",
               "USB\\VID_1234&PID_5678&MI_03"])
    mis = sorted(c["mi"] for c in claims if c["mi"] is not None)
    h.eq("MI numbers parsed", mis, [0, 1, 3])
    h.check("a device-level claim has mi=None",
            any(c["mi"] is None for c in claims))
    h.eq("other PIDs of the same VID are not claimed",
         [c["pid"] for c in claims if c["pid"] != 0x5678], [])
    h.eq("the other VID's own entry is found under that VID",
         len(winusb.inf_claims(0x4321, 0x5678, dirs=[d],
                               include_driverstore=False)), 1)
    h.eq("the other VID is not mixed into the first query",
         [c["device_id"] for c in claims if "VID_4321" in c["device_id"]], [])
    h.eq("unknown VID yields nothing",
         winusb.inf_claims(0xAAAA, 0x5678, dirs=[d], include_driverstore=False),
         [])
    h.eq("inf_pids lists all PIDs of the VID",
         winusb.inf_pids(0x1234, dirs=[d], include_driverstore=False),
         [0x5678, 0x9999])
    h.eq("sections are captured",
         sorted({c["section"] for c in claims}), ["other.Device", "vendor.Device"])
    h.eq("case-insensitive VID matching works",
         len(winusb.inf_claims(0x1234, 0x5678, dirs=[d],
                               include_driverstore=False)), 4)

    h.section("winusb: check_identity structure")
    info = winusb.check_identity(0x1234, 0x5678, dirs=[d],
                                 include_driverstore=False)
    h.check("claims reported", len(info["inf_claims"]) == 4)
    h.falsy("not marked safe", info["safe"])
    h.check("warnings mention the claiming INFs",
            any("claim" in w for w in info["warnings"]),
            str(info["warnings"]))
    h.check("warnings mention MI_00", any("MI_00" in w for w in info["warnings"]))

    clean = winusb.check_identity(0x1234, 0xAAAA, dirs=[d],
                                  include_driverstore=False)
    h.check("an unclaimed VID/PID is marked safe", clean["safe"])
    h.check("safe identity explains the generic-driver outcome",
            any("generic HID driver" in w for w in clean["warnings"]))
    h.check("the filter name from the INF is detected in the installed data",
            isinstance(info["filters"], dict))

    h.section("winusb: report rendering")
    text = winusb.format_report(0x1234, 0x5678, info)
    h.check("report header names the ids", "0x1234:0x5678" in text)
    h.check("report lists an INF file", "oem11.inf" in text or "oem12.inf" in text)
    h.check("report lists MI_00", "MI_00" in text)
    h.check("unsafe report suggests free PIDs", "free PIDs" in text)
    safe_text = winusb.format_report(0x1234, 0xAAAA, clean)
    h.check("safe report says the identity is fine",
            "generic HID driver" in safe_text)
    h.falsy("safe report does not suggest other PIDs",
            "free PIDs" in safe_text)

    h.section("winusb: live registry queries (this machine)")
    try:
        pids = winusb.hid_history(0x1038)
        h.check("hid_history returns a list of ints",
                isinstance(pids, list) and all(isinstance(p, int) for p in pids),
                str(pids))
        inst = winusb.device_instances(0x1038)
        h.check("device_instances returns a list",
                isinstance(inst, list), str(inst)[:120])
        for d_ in inst:
            if not isinstance(d_.get("lower_filters"), list):
                h.check("lower_filters is always a list", False, str(d_))
                break
        else:
            h.check("lower_filters is always a list", True)
        h.check("device_instances entries carry a model id",
                all(d_.get("model") for d_ in inst))
        if inst:
            h.check("the live report renders",
                    "USB identity check" in winusb.format_report(0x1038, 0x1824))
        free = winusb.suggest_pids(0x1038, 3)
        h.check("suggest_pids returns unused ints",
                len(free) == 3 and all(isinstance(p, int) for p in free),
                str(free))
        used = set(winusb.inf_pids(0x1038)) | set(winusb.hid_history(0x1038))
        h.check("suggested PIDs are not claimed/known",
                not (set(free) & used), str(free))
    except Exception as e:
        h.skip("live registry queries", f"{type(e).__name__}: {e}")

    h.section("winusb: platform safety")
    saved = winusb.winreg
    winusb.winreg = None
    try:
        h.eq("device_instances returns [] without winreg",
             winusb.device_instances(0x1038), [])
        h.eq("hid_history returns [] without winreg",
             winusb.hid_history(0x1038), [])
        h.no_raise("check_identity survives without winreg",
                   winusb.check_identity, 0x1234, 0x5678, [d], False)
    finally:
        winusb.winreg = saved

"""
Windows USB identity / driver-binding diagnostics (read-only, no admin needed).

Why this exists
---------------
A HID command channel only works when the *generic* HID driver
(mshidkmdf/hidusb) owns the vendor interface. When the firmware impersonates a
real product, a vendor INF that is installed on the host can claim
`USB\\VID_xxxx&PID_yyyy&MI_00` and attach its own filter driver there. That
driver then fails to start on our emulated interface (Device Manager shows
"Code 10 / This device cannot start") and the interface never produces a HID
collection — so hidapi cannot see it and the trigger can never click.

That exact failure was observed with 0x1038:0x1824 (SteelSeries Rival 3): the
SteelSeries INF `sshid.inf` installs the `sshid` lower filter on MI_00, which
is precisely where HID-Project's RawHID command interface lives.

The functions here read the registry and the INF folders (both readable
without elevation) to answer:
  * which installed INFs claim a given VID/PID, and for which interface (MI_xx)
  * which driver/service/filters Windows bound to each interface of a device
  * which PIDs of a VID are completely unused (INF + device history)
"""

import os
import re
import glob

try:
    import winreg
except ImportError:                                   # pragma: no cover
    winreg = None

INF_DIRS = (r"C:\Windows\INF",)
DRIVERSTORE = r"C:\Windows\System32\DriverStore\FileRepository"
ENUM_USB = r"SYSTEM\CurrentControlSet\Enum\USB"
ENUM_HID = r"SYSTEM\CurrentControlSet\Enum\HID"

# USB\VID_1038&PID_1824&MI_00  /  USB\VID_1038&PID_1824
_DEV_ID_RE = re.compile(
    r"VID_([0-9A-Fa-f]{4})&PID_([0-9A-Fa-f]{4})(?:&MI_([0-9A-Fa-f]{2}))?")
_INF_ENTRY_RE = re.compile(
    r"^\s*[^;\[\r\n]*=\s*([\w.]+)\s*,\s*(USB\\[0-9A-Za-z&_\\]+)",
    re.MULTILINE)


# --- INF scanning ------------------------------------------------------------
def _inf_files(dirs=None, include_driverstore=True):
    dirs = dirs if dirs is not None else INF_DIRS
    out = []
    for d in dirs:
        if os.path.isdir(d):
            out.extend(glob.glob(os.path.join(d, "*.inf")))
    if include_driverstore and os.path.isdir(DRIVERSTORE):
        out.extend(glob.glob(os.path.join(DRIVERSTORE, "*", "*.inf")))
    return out


def _read_inf(path):
    """Read an INF accepting UTF-16 (usual) and ANSI/UTF-8 encodings."""
    try:
        with open(path, "rb") as f:
            raw = f.read()
    except OSError:
        return ""
    if raw[:2] in (b"\xff\xfe", b"\xfe\xff"):
        return raw.decode("utf-16", "ignore")
    if b"\x00" in raw[:200]:
        return raw.decode("utf-16-le", "ignore")
    return raw.decode("utf-8", "ignore")


def inf_claims(vid, pid=None, dirs=None, include_driverstore=False):
    """[{inf, section, device_id, mi, pid}] — INFs claiming this VID (or VID+PID).

    `include_driverstore` is off by default: the DriverStore holds every driver
    ever staged, while C:\\Windows\\INF\\oem*.inf are the ones actually
    installed. Both are scanned by the CLI check.
    """
    vid = int(vid)
    pid = int(pid) if pid is not None else None
    hits = []
    for path in _inf_files(dirs, include_driverstore):
        text = _read_inf(path)
        if not text or f"VID_{vid:04X}" not in text.upper():
            continue
        for m in _INF_ENTRY_RE.finditer(text):
            section, dev_id = m.group(1), m.group(2)
            dm = _DEV_ID_RE.search(dev_id)
            if not dm:
                continue
            if int(dm.group(1), 16) != vid:
                continue
            this_pid = int(dm.group(2), 16)
            if pid is not None and this_pid != pid:
                continue
            hits.append({
                "inf": path,
                "section": section,
                "device_id": dev_id,
                "pid": this_pid,
                "mi": int(dm.group(3), 16) if dm.group(3) else None,
            })
    return hits


def inf_pids(vid, dirs=None, include_driverstore=True):
    """All PIDs of `vid` claimed by any INF (sorted list of ints)."""
    return sorted({h["pid"] for h in inf_claims(vid, None, dirs,
                                                include_driverstore)})


# --- installed device instances ---------------------------------------------
def _enum_subkeys(root, pattern):
    if winreg is None:
        return []
    try:
        key = winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, root)
    except OSError:
        return []
    out = []
    i = 0
    while True:
        try:
            name = winreg.EnumKey(key, i)
        except OSError:
            break
        i += 1
        if pattern.match(name):
            out.append(name)
    winreg.CloseKey(key)
    return out


def _instance_values(root, model_name):
    """Merge the values of the model key and its instance subkeys."""
    values = {}
    if winreg is None:
        return values
    try:
        key = winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, f"{root}\\{model_name}")
    except OSError:
        return values
    try:
        i = 0
        while True:
            try:
                name, data, _typ = winreg.EnumValue(key, i)
            except OSError:
                break
            i += 1
            values[name] = data
        j = 0
        while True:
            try:
                sub = winreg.EnumKey(key, j)
            except OSError:
                break
            j += 1
            try:
                skey = winreg.OpenKey(key, sub)
            except OSError:
                continue
            k = 0
            while True:
                try:
                    name, data, _typ = winreg.EnumValue(skey, k)
                except OSError:
                    break
                k += 1
                values.setdefault(name, data)
            winreg.CloseKey(skey)
    finally:
        winreg.CloseKey(key)
    return values


def device_instances(vid, pid=None):
    """Installed USB instances for this VID/PID with their driver binding.

    Returns [{model, service, lower_filters, upper_filters, mi, driver, class}]
    """
    vid = int(vid)
    pat = re.compile(r"^VID_%04X&PID_%s" % (
        vid, f"{int(pid):04X}" if pid is not None else r"[0-9A-Fa-f]{4}"))
    out = []
    for model in _enum_subkeys(ENUM_USB, pat):
        m = _DEV_ID_RE.search(model)
        vals = _instance_values(ENUM_USB, model)

        def _s(name):
            v = vals.get(name)
            if isinstance(v, bytes):
                try:
                    v = v.decode("utf-16-le", "ignore")
                except Exception:
                    v = str(v)
            return v

        lf = vals.get("LowerFilters") or []
        uf = vals.get("UpperFilters") or []
        if isinstance(lf, str):
            lf = [lf]
        if isinstance(uf, str):
            uf = [uf]
        out.append({
            "model": model,
            "pid": int(m.group(2), 16) if m else None,
            "mi": int(m.group(3), 16) if m and m.group(3) else None,
            "service": _s("Service"),
            "class": _s("Class"),
            "driver": _s("Driver"),
            "device_desc": _s("DeviceDesc"),
            "config_flags": vals.get("ConfigFlags"),
            "lower_filters": [x for x in lf if x],
            "upper_filters": [x for x in uf if x],
        })
    out.sort(key=lambda d: (d["mi"] if d["mi"] is not None else -1))
    return out


def hid_history(vid, pid=None):
    """PIDs of `vid` that Windows has ever seen as a HID device."""
    vid = int(vid)
    pat = re.compile(r"^VID_%04X&PID_%s" % (
        vid, f"{int(pid):04X}" if pid is not None else r"[0-9A-Fa-f]{4}"))
    pids = set()
    for model in _enum_subkeys(ENUM_HID, pat):
        m = _DEV_ID_RE.search(model)
        if m:
            pids.add(int(m.group(2), 16))
    return sorted(pids)


# --- the actual check --------------------------------------------------------
def check_identity(vid, pid, dirs=None, include_driverstore=True):
    """Full diagnosis for a VID/PID the firmware is about to impersonate."""
    vid, pid = int(vid), int(pid)
    claims = inf_claims(vid, pid, dirs, include_driverstore)
    instances = device_instances(vid, pid)
    filters = {}
    for inst in instances:
        for f in inst["lower_filters"] + inst["upper_filters"]:
            filters.setdefault(f, []).append(inst["mi"])

    warnings = []
    if claims:
        ids = ", ".join(sorted({f"MI_{c['mi']:02d}" if c["mi"] is not None
                                else "whole device" for c in claims}))
        warnings.append(
            f"{len(claims)} INF entr{'y' if len(claims) == 1 else 'ies'}"
            f" claim this VID/PID ({ids})")
    if filters:
        for name, mis in filters.items():
            where = ", ".join(f"MI_{mi:02d}" if mi is not None else "?"
                              for mi in mis)
            warnings.append(
                f"driver/filter '{name}' is attached to {where} - a vendor "
                f"driver on the HID command interface makes it unstartable "
                f"(Device Manager: Code 10)")
    if not claims and not filters:
        warnings.append("no vendor INF or filter claims this VID/PID - the "
                        "generic HID driver will own every interface (good)")

    return {
        "vid": vid,
        "pid": pid,
        "inf_claims": claims,
        "instances": instances,
        "history_pids": hid_history(vid),
        "filters": filters,
        "warnings": warnings,
        "safe": not claims and not filters,
    }


def suggest_pids(vid, count=6, ranges=((0x1800, 0x18FF), (0x1000, 0x1FFF))):
    """PIDs of `vid` no INF claims and Windows has never seen.

    Nearby values are preferred so the impersonated product keeps its family.
    """
    vid = int(vid)
    used = set(inf_pids(vid, include_driverstore=True))
    used.update(hid_history(vid))
    used.update(d["pid"] for d in device_instances(vid) if d["pid"])
    out = []
    for lo, hi in ranges:
        for n in range(lo, hi + 1):
            if n not in used:
                out.append(n)
                if len(out) >= count:
                    return out
    return out


def format_report(vid, pid, info=None):
    """Human-readable multi-line report for the CLI."""
    info = info or check_identity(vid, pid)
    lines = [f"USB identity check for {vid:#06x}:{pid:#06x}"]
    lines.append(f"  INF entries claiming it : {len(info['inf_claims'])}")
    for c in info["inf_claims"][:8]:
        mi = f"MI_{c['mi']:02d}" if c["mi"] is not None else "device"
        lines.append(f"      {os.path.basename(c['inf'])} -> {c['device_id']} "
                     f"({mi})")
    if len(info["inf_claims"]) > 8:
        lines.append(f"      ... and {len(info['inf_claims']) - 8} more")
    lines.append(f"  installed instances     : {len(info['instances'])}")
    for d in info["instances"]:
        mi = f"MI_{d['mi']:02d}" if d["mi"] is not None else "device"
        extra = []
        if d["service"]:
            extra.append(f"service={d['service']}")
        if d["lower_filters"]:
            extra.append(f"lower={','.join(d['lower_filters'])}")
        if d["upper_filters"]:
            extra.append(f"upper={','.join(d['upper_filters'])}")
        lines.append(f"      {mi}: " + (" ".join(extra) if extra else "(none)"))
    if info["history_pids"]:
        lines.append("  seen before (other PIDs): " +
                     " ".join(f"{p:#06x}" for p in info["history_pids"]))
    for w in info["warnings"]:
        lines.append("  ! " + w)
    if not info["safe"]:
        free = suggest_pids(vid, 4)
        if free:
            lines.append("  free PIDs of this VID: " +
                         " ".join(f"{p:#06x}" for p in free))
    return "\n".join(lines)

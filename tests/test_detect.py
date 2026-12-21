import numpy as np

from core.detect import Detector, _rgb_u8

CFG = {"color": [250, 100, 250], "color_tolerance": 70}


def solid(rgb, size=10):
    """A whole square filled with one colour (BGRA)."""
    px = np.array([rgb[2], rgb[1], rgb[0], 255], np.uint8)
    return np.tile(px, (size * size, 1)).reshape(size, size, 4)


def at(rgb, row, col, size=10, base=(0, 0, 0)):
    """A `base` square with a single pixel of `rgb` at (row, col)."""
    frame = solid(base, size)
    frame[row, col] = np.array([rgb[2], rgb[1], rgb[0], 255], np.uint8)
    return frame


def run(h):
    h.section("detect: BGRA -> RGB")
    px = _rgb_u8(np.array([[[0, 0, 255, 255]]], np.uint8))
    h.eq("BGRA [0,0,255] is pure red in RGB", [int(x) for x in px[0]],
         [255, 0, 0])
    px = _rgb_u8(np.array([[[10, 20, 30, 40]]], np.uint8))
    h.eq("channel order B,G,R -> R,G,B", [int(x) for x in px[0]], [30, 20, 10])

    h.section("detect: one matching pixel anywhere in the zone fires")
    det = Detector({"color": [250, 100, 250], "color_tolerance": 70})
    h.check("a full head fires",
            det.ratio_present(solid((250, 100, 250)))[0])
    h.check("the exact crosshair pixel fires",
            det.ratio_present(at((250, 100, 250), 5, 5))[0])
    h.check("a single pixel in the corner of the box fires",
            det.ratio_present(at((250, 100, 250), 0, 0))[0])
    h.check("a single pixel at the far edge fires",
            det.ratio_present(at((250, 100, 250), 9, 9))[0])
    h.check("a 2-pixel outline fires",
            det.ratio_present(at((250, 100, 250), 3, 7))[0])
    h.falsy("a zone with no matching pixel does not fire",
            det.ratio_present(solid((0, 0, 0)))[0])
    h.near("the matched share is reported for information",
           det.ratio_present(at((250, 100, 250), 5, 5))[1], 1 / 100, 1e-9)
    h.eq("no pixel count, no threshold, no radius - just > 0",
         [Detector({"color": [250, 100, 250], "color_tolerance": 70})
          .ratio_present(at((250, 100, 250), r, c))[0]
          for r, c in ((0, 0), (0, 9), (9, 0), (9, 9), (4, 4))],
         [True, True, True, True, True])
    h.check("a 1x1 frame works (the zone can be a single pixel)",
            Detector({"color": [250, 100, 250], "color_tolerance": 70})
            .ratio_present(np.array([[[250, 100, 250, 255]]], np.uint8))[0])

    h.section("detect: tolerance box")
    h.check("exact colour matches",
            det.ratio_present(solid((250, 100, 250)))[0])
    h.check("just inside the tolerance edge it matches",
            det.ratio_present(solid((250 - 69, 100 - 69, 250 - 69)))[0])
    h.falsy("exactly at the edge is out (strict, like the reference)",
            det.ratio_present(solid((250 - 70, 100 - 70, 250 - 70)))[0])
    h.falsy("one channel outside the box is rejected",
            det.ratio_present(solid((250, 100 + 71, 250)))[0])
    h.check("tolerance=0 still matches the exact colour",
            Detector({"color": [250, 100, 250], "color_tolerance": 0})
            .ratio_present(solid((250, 100, 250)))[0])
    det2 = Detector({"color": [176, 56, 184], "color_tolerance": 80})
    for rgb in ((240, 64, 240), (164, 59, 187), (112, 48, 128)):
        h.check(f"the glow shade {rgb} matches",
                det2.ratio_present(solid(rgb))[0])
    for rgb in ((206, 172, 137), (230, 205, 175)):
        h.falsy(f"the wall shade {rgb} does not",
                det2.ratio_present(solid(rgb))[0])
    h.check("a bright pixel is not rejected by a brightness cap",
            det2.ratio_present(solid((255, 130, 255)))[0])
    h.check("a grey pixel is not rejected by a saturation floor",
            det2.ratio_present(solid((176, 56, 184)))[0])

    h.section("detect: edge trigger")
    det = Detector(CFG)
    h.check("rising edge fires", det.edge_fire(True))
    h.falsy("no repeat while present", det.edge_fire(True))
    h.falsy("no fire on falling edge", det.edge_fire(False))
    h.check("second rising edge fires again", det.edge_fire(True))
    det.reset_edge()
    h.check("reset_edge() re-arms the trigger", det.edge_fire(True))
    h.falsy("reset_edge() does not itself fire", det.edge_fire(True))

    h.section("detect: config object support")
    from core import config as config_mod
    det = Detector(config_mod.Config("x", dict(config_mod.DEFAULTS)))
    h.check("Detector accepts a Config instance",
            det.ratio_present(solid((250, 100, 250)))[0])
    det = Detector({})
    h.check("Detector works with an empty config (fallbacks)",
            det.ratio_present(solid((250, 100, 250)))[0])
    h.eq("ratio is always 0..1 for random frames",
         all(0.0 <= Detector(CFG).ratio_present(
             np.random.randint(0, 255, (13, 13, 4)).astype(np.uint8))[1] <= 1.0
             for _ in range(5)), True)

    h.section("detect: numeric hotkey compatibility (other tools' configs)")
    from core import codec as codec_mod
    h.eq("XButton2 as a name and as a VK code agree",
         codec_mod.gate_bit_for("xbutton2"), codec_mod.gate_bit_for("0x06"))
    h.eq("a bare decimal code works too",
         codec_mod.gate_bit_for("6"), codec_mod.gate_bit_for("xbutton2"))
    h.eq("M4/XButton1 is bit 3", codec_mod.gate_bit_for("0x05"), 3)
    h.eq("the board's gate bit maps back to a Windows key name",
         codec_mod.gate_hotkey_name("0x06"), "xbutton2")

    h.section("detect: keyboard gates (the board cannot see the keyboard)")
    h.eq("left Alt is a KEY gate", codec_mod.gate_kind("lalt"),
         ("key", "lalt"))
    h.eq("its raw code resolves the same way",
         codec_mod.gate_kind("0xA4"), ("key", "lalt"))
    h.eq("a mouse button is still a MOUSE gate",
         codec_mod.gate_kind("xbutton2"), ("mouse", 4))
    h.eq("a key gate has no button bit for the board",
         codec_mod.gate_bit_for("lalt"), 0xFF)
    h.eq("so the board is told 'no gate' and the PC gates instead",
         codec_mod.gate_hotkey_name("lalt"), "lalt")
    h.eq("'none' disables gating entirely",
         codec_mod.gate_kind("none"), ("none", None))
    from core import config as cfg_mod
    h.eq("the config accepts a key gate",
         cfg_mod.Config("x", {"gate_button": "lalt"}).gate_button(), "lalt")
    h.eq("and keeps a numeric mouse code",
         cfg_mod.Config("x", {"gate_button": "0x06"}).gate_button(), "0x06")
    h.eq("garbage falls back to XButton2",
         cfg_mod.Config("x", {"gate_button": "??"}).gate_button(), "xbutton2")
    from core import hotkeys as hotkeys_mod
    h.eq('a raw VK code resolves ("0x06" = XButton2)',
         hotkeys_mod._vk("0x06"), 0x06)
    h.eq('a hex letter key resolves ("k")', hotkeys_mod._vk("k"), 0x4B)
    h.eq("nonsense resolves to None",
         hotkeys_mod._vk("definitely-not-a-key"), None)

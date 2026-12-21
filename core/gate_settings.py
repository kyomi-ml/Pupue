"""Edit only the trigger gate in the selected terminal profile."""

from . import codec, config, paths


def _gate_name(value):
    kind, button = codec.gate_kind(value, default=("invalid", None))
    if kind == "mouse":
        return codec.button_name_for_bit(button)
    if kind == "key":
        return button
    return None


def edit_gate(cfg, *, read=input, write=print) -> bool:
    """Apply an accepted gate, returning false for empty or invalid input.

    EOF and Ctrl+C propagate so the caller can end the session. A profile write
    failure leaves the valid choice available for the current session.
    """
    write(f"Current gate is {_gate_name(cfg.gate_button()) or cfg.gate_button()}.")
    write("Mouse examples include Left, Right, Middle, XButton1 (M4) and XButton2 (M5).")
    write("Keyboard examples include LAlt, RAlt, LCtrl and Shift. Codes such as 0x06 also work.")
    entered = read("Enter a gate button, or press Enter to cancel. ").strip()
    if not entered:
        write("Gate edit canceled.")
        return False
    gate = _gate_name(entered)
    if gate is None:
        write("Choose a supported mouse button or keyboard modifier.")
        return False
    try:
        paths.update_profile_field(cfg.path, "gate_button", gate)
    except config._READ_ERRORS:
        message = f"Gate set to {gate} for this session only. The profile could not be saved."
    else:
        message = f"Gate set to {gate} in the selected profile."
    cfg.data["gate_button"] = gate
    write(message)
    if cfg.get("always_enabled", False):
        write("Your always-enabled setting takes precedence over the gate.")
    return True

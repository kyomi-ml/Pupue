//! Compile-time resources: the portable default profile and the verified
//! firmware update bundle. Keeping them in the single exe makes it runnable on
//! another PC without adjacent configuration or bundle folders.

pub const DEFAULT_CONFIG: &[u8] = include_bytes!("../assets/default-config.json");

pub const FIRMWARE_MANIFEST: &[u8] = include_bytes!("../assets/firmware_update/manifest.json");

pub const FIRMWARE_ASSETS: &[(&str, &[u8])] = &[
    (
        "avrdude.exe",
        include_bytes!("../assets/firmware_update/avrdude.exe"),
    ),
    (
        "avrdude.conf",
        include_bytes!("../assets/firmware_update/avrdude.conf"),
    ),
    (
        "leonardo.hex",
        include_bytes!("../assets/firmware_update/leonardo.hex"),
    ),
    (
        "LICENSE.avrdude.txt",
        include_bytes!("../assets/firmware_update/LICENSE.avrdude.txt"),
    ),
    (
        "THIRD-PARTY-NOTICES.txt",
        include_bytes!("../assets/firmware_update/THIRD-PARTY-NOTICES.txt"),
    ),
];

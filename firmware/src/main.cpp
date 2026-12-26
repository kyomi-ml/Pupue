/*
 * Pupue Leonardo firmware revision 8 (PlatformIO)
 * ========================================
 * Arduino Leonardo R3 + USB Host Shield 2.0 + ATTACK SHARK R5 ULTRA
 * (ATmega32u4)
 *
 * PASS-THROUGH (never gated, never blocked)
 * -----------------------------------------
 * The physical path remains available without the PC application. Valid
 * reports drive movement, 5 buttons (incl. XButton1/XButton2) and the wheel.
 * The bot may only ADD the left button (only while the physical left button
 * is not already down, see "button arbitration") and relative movement via
 * CMD_AIM_MOVE, which is summed into the same pending accumulator as the
 * physical mouse. It can never hide or block a physical report.
 *
 * COMMAND CHANNEL (protocol v5)
 * -----------------------------
 * 64-byte RawHID reports from the PC. See core/codec.py for the
 * session nonce, sequence, five-byte tag and payload length encoding.
 *
 * Commands:
 *   0x01 CMD_CLICK       fire LMB using the current timing (authenticated)
 *   0x02 CMD_SET_TIMING  payload = dmin,dmax,hmin,hmax, each 1..254
 *                        (max exclusive: 5,16 -> 5..15 ms)
 *   0x03 CMD_PING        ONLY unauthenticated command (public tag). Answers
 *                        with PONG so the PC can tell "old firmware" from
 *                        "wrong key" instead of failing silently.
 *   0x04 CMD_DIAG        sample the raw mouse frames for N ms (report filter)
 *   0x05 CMD_FRAME_POLICY pin which report length is the mouse (0 = auto)
 *   0x06 CMD_STATS       answer with counters + the timing drawn last
 *   0x07 CMD_TRIGGER_STATE  board-side trigger: the PC only reports "colour is
 *                        present / gone", the BOARD owns gate, mode, rate limit
 *                        and press timing (see "board-side trigger")
 *   0x08 CMD_SET_GATE    gate button bit, mode flags, interval/jitter, caps
 *   0x09 CMD_TRIGGER_STOP immediate stop: disarm, release, drop pending click
 *   0x0A CMD_SAVE        persist the current policy/timing to EEPROM
 *   0x0B CMD_LOAD        load the persisted policy/timing from EEPROM
 *   0x0C CMD_SELFTEST    power-on self-test: USB host, EEPROM, WDT, RawHID
 *   0x0F CMD_AIM_MOVE    authenticated relative mouse move: signed 16-bit
 *                        little-endian dx,dy (4-byte payload). Each axis is
 *                        clamped to +/-512 and joins the same pending/flush
 *                        path as physical movement.
 *   0xFF CMD_NOISE       authenticated, then ignored
 *   0x83 CMD_PONG        board -> PC reply (includes capability bits)
 *   0x84 CMD_DIAG_DATA   board -> PC sampler reply
 *   0x86 CMD_STATS_DATA  board -> PC counters reply
 *   0x8C CMD_SELFTEST_DATA board -> PC POST reply
 *
 * BOARD-SIDE TRIGGER (protocol v4)
 * --------------------------------
 * The PC has to look at the screen, but everything else lives here: the gate is
 * the PHYSICAL button bit seen on the wire (not a Windows key state, so it is
 * immune to remapping and to any key capture), the repeat rate, the jitter, the
 * per-second cap and the press timing are all board state. The PC sends one
 * small authenticated "colour present / absent" frame, and that state EXPIRES
 * after a TTL: if the PC stalls, is killed or the cable is pulled, the board
 * stops clicking by itself instead of firing forever.
 *
 * Click state machine: fully non-blocking, delay before press and hold length
 * are randomized on the board, plus a cooldown against double fires.
 *
 * The packaged Rival 3 image uses one USB device with separate mouse
 * and RawHID functions. Only pointer reports are translated. The USB
 * Host Shield does not expose a downstream vendor configuration channel.
 */

#include <Arduino.h>
#include <EEPROM.h>

#include <HID-Project.h>
#include <SPI.h>
#include <Usb.h>
#include <hiduniversal.h>
#include "hidmouserptparser.h"

#ifdef ENABLE_WDT
#include <avr/wdt.h>
#endif

// --- Protocol ---------------------------------------------------------------
// The frame layout is unchanged from v4. The colour trigger path is untouched.
#define PROTO_VERSION    5
#define FIRMWARE_VERSION 8
// v7: microsecond click timing, sliding 1000/max-per-second cap, PING only
// proposes a nonce (the previous session survives its grace window), and a
// PONG flood is rate-limited.
// v8: CMD_AIM_MOVE (0x0F) adds authenticated relative movement from the PC,
// advertised by CAP_AIM_MOVE, and the command flood cap is raised to 400/s so
// a 60 Hz aim stream plus trigger/state/stats traffic is not cut off. The wire
// format is still protocol v5, so an old board simply lacks the new command
// and capability bit.

#ifndef AUTH_KEY
#define AUTH_KEY         0xE21D217EUL
#endif

#define CMD_CLICK       0x01
#define CMD_SET_TIMING  0x02
#define CMD_PING        0x03
#define CMD_DIAG        0x04
#define CMD_FRAME_POLICY 0x05
#define CMD_STATS       0x06
#define CMD_TRIGGER_STATE 0x07
#define CMD_SET_GATE    0x08
#define CMD_TRIGGER_STOP 0x09
#define CMD_SAVE        0x0A
#define CMD_LOAD        0x0B
#define CMD_SELFTEST    0x0C
#ifdef PUPUE_BOARD_ID
#define CMD_BOARD_REGISTER 0x0E
#endif
#define CMD_AIM_MOVE    0x0F
#define CMD_NOISE       0xFF
#define CMD_PONG        0x83
#define CMD_DIAG_DATA   0x84
#define CMD_STATS_DATA  0x86
#define CMD_SELFTEST_DATA 0x8C

// Capability bits in PONG bytes 17..20. Keep old bits stable: a client uses
// them to decide whether a command exists instead of guessing from the build.
#define CAP_BOARD_TRIGGER (1UL << 0)
#define CAP_EEPROM        (1UL << 1)
#define CAP_STATS         (1UL << 2)
#define CAP_DIAG          (1UL << 3)
#define CAP_FRAME_POLICY  (1UL << 4)
#define CAP_SELFTEST      (1UL << 5)
#define CAP_WATCHDOG      (1UL << 6)
#define CAP_AIM_MOVE      (1UL << 7)
#ifdef PUPUE_BOARD_ID
#define CAP_BOARD_ID      (1UL << 8)
#else
#define CAP_BOARD_ID      0UL
#endif
#define BOARD_CAPS (CAP_BOARD_TRIGGER | CAP_EEPROM | CAP_STATS | CAP_DIAG | \
                    CAP_FRAME_POLICY | CAP_SELFTEST | CAP_WATCHDOG | \
                    CAP_AIM_MOVE | CAP_BOARD_ID)


// Public tag of the one unauthenticated command (CMD_PING). This is what lets a
// client holding the wrong key still learn the board's key fingerprint.
#define PUBLIC_TAG      0x5A17C3UL

// A burst of more than this many authenticated commands in one second (from any
// source that holds the key) is treated as a flood: the board disarms and
// ignores commands for CMD_FLOOD_LOCK_MS. CMD_TRIGGER_STOP and the plaintext
// PING are always allowed through.
//
// The limit has to sit ABOVE any legitimate rate: 60-75 Hz trigger_state plus
// 60 Hz aim steps plus stats/noise traffic. The previous 150/s cap would cut
// off the aim stream. 400/s still stops a runaway process (thousands/s).
#define CMD_FLOOD_PER_SEC 400
#define CMD_FLOOD_LOCK_MS 2000
static uint16_t cmdLocked = 0;

// --- USB Host Shield (mouse -> shield -> Leonardo -> PC) ---
static USB Usb;
static HIDMouseReportParser Mou(nullptr);
// Expose the descriptor values cached at enumeration. Never issue an extra
// control transfer during a diagnostic query or reuse an upstream identifier.
class DownstreamHid : public HIDUniversal {
    uint32_t firstFailureMs = 0;
    uint8_t failures = 0;
public:
    uint8_t lastError = 0;
    uint16_t pollErrors = 0;
    explicit DownstreamHid(USB *usb) : HIDUniversal(usb) {}
    uint16_t vendor() const { return VID; }
    uint16_t product() const { return PID; }
    uint8_t intervalMs() const { return pollInterval; }
    uint8_t Poll() override;
    uint8_t OnInitSuccessful() override {
        Mou.layoutLength = Mou.layoutId = 0;
        Mou.layoutMask = 0xFF;
        // HIDUniversal routes all interfaces to the same parser. A layout
        // from one interface cannot safely describe a composite receiver.
        MouseDescriptor descriptor;
        if (bNumIface == 1 && !GetReportDescr(hidInterfaces[0].bmInterface, &descriptor)) {
            Mou.layoutLength = descriptor.length;
            Mou.layoutId = descriptor.reportId;
            Mou.layoutMask = descriptor.buttonMask;
        }
        return 0;
    }
    bool pollFault() const { return failures > 8; }
    uint8_t Release() override {
        Mou.layoutLength = Mou.layoutId = 0;
        Mou.layoutMask = 0xFF;
        failures = 0;
        return HIDUniversal::Release();
    }
};
static DownstreamHid Hid(&Usb);

uint8_t DownstreamHid::Poll() {
    // The pinned HIDUniversal advances qNextPollTime only when an actual
    // transfer is due. Its no-op success between transfers is not evidence
    // of recovery. A quiet receiver may legitimately respond NAK forever.
    const uint32_t previous = qNextPollTime;
    const uint16_t reports = Mou.totalReports;
    const uint8_t result = HIDUniversal::Poll();
    if (qNextPollTime != previous) {
        // A later interface can fail after a working pointer returned data.
        if (!result || result == hrNAK || (Mou.totalReports != reports && Mou.lastFlags == 1)) failures = 0;
        else {
            lastError = result;
            countEvent(pollErrors);
            if (!failures) firstFailureMs = millis();
            if (failures < 8) ++failures;
            // Only a real error can cross the threshold, never time alone.
            if (failures == 8 && (uint32_t)(millis() - firstFailureMs) >= 500) ++failures;
        }
    }
    return result;
}

#if DEBUG_SERIAL
bool debugRaw = true;
#endif

// Host shield button bitmasks (same as HID report buf[0])
#define HS_BTN_LEFT   1
#define HS_BTN_RIGHT  2
#define HS_BTN_MIDDLE 4
#define HS_BTN_PREV   8    // XButton1 = M4
#define HS_BTN_NEXT   16   // XButton2 = M5

// --- RawHID buffer ---
static uint8_t rawhidData[64];
static constexpr uint8_t reportHeaderSize = 10;
static constexpr uint8_t maxPayloadSize = sizeof(rawhidData) - reportHeaderSize;

// --- power-on / link health -------------------------------------------------
// The physical path starts at boot and recovers independently of RawHID.
static bool usbHostReady = false;
static uint16_t hostRetries, policyCommits, journalSequence;
static uint8_t journalEvents[8], journalCount, journalWritten;
static bool eepromFault, safeBoot, hostRecovering;
static uint8_t crashStreak;
static uint32_t hostFaultStart;
// SRAM only. Never wear EEPROM recording normal power cycles. Some Caterina
// versions clear MCUSR before the sketch starts. A guarded marker provides
// a best-effort indication of a reset during the first 20 s of startup.
static volatile uint16_t bootGuard __attribute__((section(".noinit")));
static bool rawHidReady = false;
static bool eePolicyValid = false;      // last load/save completed with a valid CRC
static uint8_t bootResetFlags = 0;
static uint8_t eePolicySource = 0;      // 0 defaults, 1 legacy, 2 slot A, 3 slot B
static uint16_t eePolicyGeneration = 0;
static bool usbBusWasRunning = false;
static uint16_t usbBusDisconnects = 0;
static uint16_t mouseDisconnects = 0;
static uint8_t hostTimeouts = 0;
static uint16_t physicalWheelReports = 0;
static int8_t lastPhysicalWheel = 0;
static uint8_t physicalButtonsSeen = 0;
static uint32_t lastEdgeMs[5];
static uint8_t edgeSeen;
static uint16_t rapidEdges, longHolds;
static bool mouseOnly, startupEnded;
static uint8_t wakeCount, motionOverflows;

#ifdef PUPUE_BOARD_ID
static constexpr uint8_t boardIdSize = 16;
static uint8_t boardId[boardIdSize] = {};
#endif

static constexpr uint8_t standardPhysicalButtons =
    HS_BTN_LEFT | HS_BTN_RIGHT | HS_BTN_MIDDLE | HS_BTN_PREV | HS_BTN_NEXT;

// The stack grows downward from RAMEND on the ATmega32U4. Track its
// sampled depth independently of the heap, without writing to spare memory
// or scanning SRAM. Interrupt-time peaks between samples can be missed.
static uint16_t minFreeRam = UINT16_MAX;
static uint16_t peakStackBytes = 0;
static void observeRam(uint16_t heap, uint16_t sp, uint16_t ramEnd) {
    const uint16_t gap = sp > heap ? sp - heap : 0;
    const uint16_t depth = ramEnd > sp ? ramEnd - sp : 0;
    if (gap < minFreeRam) minFreeRam = gap;
    if (depth > peakStackBytes) peakStackBytes = depth;
}
#ifdef __AVR__
extern "C" {
    extern char __data_load_end;
    extern char __heap_start;
    extern char *__brkval;
}
static void sampleRamGap() {
    const uintptr_t heap = (uintptr_t)(__brkval ? __brkval : &__heap_start);
    observeRam(heap, SP, RAMEND);
}
#else
static void sampleRamGap() {}
#endif

// --- Click state machine (non-blocking) ---
// Defaults match config.json (delay_min/max, hold_min/max): a board that has
// never been told a timing still behaves like the shipped profile.
static uint16_t clkDelayMin = 1;    // delay before press (ms), inclusive
static uint16_t clkDelayMax = 3;    // exclusive -> 1..2
static uint16_t clkHoldMin  = 16;   // hold (ms), inclusive
static uint16_t clkHoldMax  = 25;   // exclusive -> 16..24

static bool clickPending = false;   // delay counted, press not sent yet
static bool clickHolding = false;   // LMB down (bot), waiting for release
static bool clickDryRun = false;    // schedule the click but never press it
static bool clickBoardControlled = false;
static uint32_t clickAtUs = 0;      // scheduled press/release instant (micros)
static uint32_t clickCooldownStartedUs = 0;
static bool clickCooldownActive = false;

// what the last click actually drew - reported back via CMD_STATS so the PC can
// show real board-side timing instead of guessing
static uint16_t lastDrawnDelayMs = 0;
static uint16_t lastDrawnHoldMs = 0;
static uint16_t clickCount = 0;

// minimum gap between two clicks (ms)
#define CLICK_COOLDOWN_MS 25
#define CLICK_COOLDOWN_US ((uint32_t)CLICK_COOLDOWN_MS * 1000UL)

static void startClickCooldown(uint32_t now) {
    clickCooldownStartedUs = now;
    clickCooldownActive = true;
}

static bool clickInCooldown(uint32_t now) {
    // Drop the expired state even while idle. An old deadline must not
    // become active again when the microsecond counter advances or wraps.
    if (clickCooldownActive &&
        (uint32_t)(now - clickCooldownStartedUs) >= CLICK_COOLDOWN_US) {
        clickCooldownActive = false;
    }
    return clickCooldownActive;
}
// Earliest interval that can never overlap the previous click's random delay,
// hold and cooldown. RequestClick() would silently drop repeats scheduled
// sooner; using the worst-case draw here gives a hard, random-proof floor.
static uint16_t minClickIntervalMs() {
    const uint32_t delayMax = clkDelayMax ? (uint32_t)clkDelayMax - 1 : 0;
    const uint32_t holdMax = clkHoldMax ? (uint32_t)clkHoldMax - 1 : 0;
    const uint32_t total = delayMax + holdMax + CLICK_COOLDOWN_MS;
    return total > 60000 ? 60000 : (uint16_t)total;
}

// --- Button arbitration -----------------------------------------------------
// The physical mouse and the bot share one HID mouse interface, so their button
// state has to be merged here instead of both sides calling Mouse.press()/
// Mouse.release(): the bot may add MOUSE_LEFT only while the user is not
// already holding it, and a bot release must never lift the user's own hold.
static uint8_t physButtons = 0;     // last mask reported by the real mouse
static bool mouseWasConnected = false;
static uint8_t gateBit = 4;         // gate button bit index (4 = XButton2)
static bool botLmb = false;         // the bot wants the left button down

// Some connected mice only send a report when a button or position changes.
// Report age is useful for diagnostics, while detach clears the actual mask.
#define PHYS_STALE_MS 120
static uint32_t physButtonsMs = 0;  // when physButtons was last refreshed

// --- Fail-safe --------------------------------------------------------------
// If the PC stops talking while the bot still holds the button, release it.
#define HOST_TIMEOUT_MS 3000
static uint32_t lastHostMs = 0;

// --- Passthrough throttle ---
#define PASS_THROTTLE_MS 1
// A single CMD_AIM_MOVE frame may add at most this many counts per axis.
#define AIM_MOVE_MAX 512
static int16_t pendX = 0, pendY = 0, pendZ = 0;
static uint32_t lastMoveFlush = 0;

// --- RNG (Xorshift32, seeded in setup) ---
static uint32_t rngState = 0xDEADBEEF;

static uint32_t xrng() {
    rngState ^= rngState << 13;
    rngState ^= rngState >> 17;
    rngState ^= rngState << 5;
    return rngState;
}

static uint32_t randRange(uint32_t minIncl, uint32_t maxExcl) {
    if (maxExcl <= minIncl) return minIncl;
    return minIncl + (xrng() % (maxExcl - minIncl));
}

// --- Keyed mixer (must match core/codec.py mix32()) ---
static uint32_t mix32(uint32_t cmd, uint32_t param, uint32_t seq, uint32_t key) {
    uint32_t h = key ^ 0x9E3779B9UL;
    h = (h ^ (cmd & 0xFF)) * 0x85EBCA6BUL;
    h = (h ^ (param & 0xFF)) * 0xC2B2AE35UL;
    h = (h ^ (seq & 0xFF)) * 0x27D4EB2FUL;
    h = (h ^ ((seq >> 8) & 0xFF)) * 0x165667B1UL;
    h ^= h >> 15;
    h *= 0x2545F491UL;
    h ^= h >> 13;
    return h;
}

static inline uint32_t tag24(uint32_t cmd, uint32_t param, uint32_t seq) {
    return mix32(cmd, param, seq, AUTH_KEY) & 0xFFFFFFUL;
}

static inline uint32_t keyFingerprint() {
    return mix32(0xA5A5UL, 0x5A5AUL, 0, AUTH_KEY) & 0xFFFFFFUL;
}

// Build fingerprint: a hash of the compile timestamp, reported in PONG so the PC
// can tell one firmware image from another (not just "version 4").
static inline uint16_t buildId() {
    const char *s = __DATE__ " " __TIME__;
    uint16_t h = 0x1234;
    while (*s) {
        h ^= (uint8_t)(*s++);
        h = (uint16_t)((h * 251) ^ (h >> 7));
    }
    return h;
}

// --- Protocol v4 integrity ---------------------------------------------------
// Session nonce: the client sends 4 random bytes in PING and the PONG echoes
// them. Every authenticated frame's MAC is bound to that nonce, so a frame
// captured from an earlier session cannot be replayed into this one.
//
// PING is deliberately unauthenticated, so any local process could otherwise
// switch the nonce and silence the real client (a denial-of-service only: it
// still cannot produce a valid MAC).  A switch is therefore *provisional*:
// the previous nonce stays acceptable for a short grace window, and the first
// authenticated frame proves which client is real.  If it carries the old
// nonce, the session is restored; if it carries the new one, the new session
// commits (old pending work is stopped at that point, not on PING).
static uint8_t sessionNonce[4] = {0, 0, 0, 0};
static uint8_t previousNonce[4] = {0, 0, 0, 0};
static bool previousNonceValid = false;
static bool nonceProvisional = false;
static uint32_t nonceGraceAt = 0;
#define NONCE_GRACE_MS 1000UL

// Replay guard state.  A new PING nonce starts a new session, so the sequence
// tracking is reset there; frames from the previous session fail the MAC.
static uint16_t seqLast = 0;
static uint32_t seqWindow = 0;
static bool seqSeen = false;

// Per-frame keystream (must match core/codec.py _pad()).
static uint32_t padState = 0;
static inline void padInit(uint32_t seq, uint32_t start) {
    padState = mix32(0x504144UL, start, seq, AUTH_KEY);   // 'PAD'
}
static inline uint8_t padNext() {
    padState = padState * 1664525UL + 1013904223UL;
    return (uint8_t)((padState >> 16) & 0xFF);
}

static inline uint32_t rotl32(uint32_t x, uint8_t n) {
    return (x << n) | (x >> (32 - n));
}

// 40-bit keyed MAC over the frame, bound to the session nonce. Must match
// core/codec.py mac40() exactly.
//
// Returns uint64_t: the value is 40 bits wide, and keeping it in a 32-bit type
// silently dropped the top byte (and the receive path shifted a uint32_t by 32,
// which is undefined behaviour on AVR). Both sides now carry the full 40 bits.
static uint64_t mac40(uint32_t cmd, uint32_t param, uint32_t seq,
                      const uint8_t *payload, uint8_t len, uint8_t *lo24,
                      const uint8_t *nonce) {
    uint32_t n32 = (uint32_t)nonce[0] |
                   ((uint32_t)nonce[1] << 8) |
                   ((uint32_t)nonce[2] << 16) |
                   ((uint32_t)nonce[3] << 24);
    uint32_t a = AUTH_KEY ^ n32 ^ 0x9E3779B9UL;
    uint32_t b = rotl32(AUTH_KEY, 7) ^ (~n32) ^ 0x85EBCA6BUL;

    uint8_t body[6 + 56];
    body[0] = (uint8_t)cmd;
    body[1] = (uint8_t)param;
    body[2] = (uint8_t)((seq >> 8) & 0xFF);
    body[3] = (uint8_t)(seq & 0xFF);
    body[4] = len;
    uint8_t n = 5;
    for (uint8_t i = 0; i < len && i < 56; i++) body[n++] = payload[i];

    for (uint8_t i = 0; i < n; i++) {
        uint32_t x = body[i];
        a = mix32(a + x + i, b, 0x5A, AUTH_KEY);
        b = mix32(b ^ x, a, 0xC3, AUTH_KEY);
    }
    if (lo24) *lo24 = (uint8_t)(a & 0xFF);   // (kept for symmetry/debug)
    return ((uint64_t)(a & 0xFFFFFFUL)) |
           ((uint64_t)(b & 0xFFFFUL) << 24);
}

// --- Pass-through callbacks: real mouse events -> PC via HID-Project ---
// Movement is accumulated and flushed on a timer so a fast mouse can't flood
// the HID endpoint and starve Usb.Task().

// Mouse.move() accepts signed bytes in [-127, 127] on all three
// axes. Preserve the remainder, including a long scroll in the same frame.
static int8_t movementChunk(int16_t value) {
    return value > 127 ? 127 : value < -127 ? -127 : (int8_t)value;
}

static void passthroughMoveSplit(int16_t x, int16_t y, int16_t z) {
    do {
        int8_t sx = movementChunk(x), sy = movementChunk(y), sz = movementChunk(z);
        Mouse.move(sx, sy, sz);
        x -= sx;
        y -= sy;
        z -= sz;
    } while (x || y || z);
}

static bool wouldOverflow(int16_t total, int16_t delta) {
    int32_t sum = (int32_t)total + delta;
    return sum < INT16_MIN || sum > INT16_MAX;
}

// Rare spill between two timed flushes. Preserve every physical count without
// dispatching any pending host input ahead of a possible STOP command.
static void spillPhysical() {
    if (motionOverflows != UINT8_MAX) ++motionOverflows;
    passthroughMoveSplit(pendX, pendY, pendZ);
    pendX = pendY = pendZ = 0;
}

static void flushMoves() {
    if (pendX == 0 && pendY == 0 && pendZ == 0) return;
    int16_t x = pendX;
    int16_t y = pendY;
    int16_t z = pendZ;
    pendX = 0;
    pendY = 0;
    pendZ = 0;
    passthroughMoveSplit(x, y, z);
}

void onMouseMove(int16_t xMovement, int16_t yMovement) {
    sampleRamGap();
    if (wouldOverflow(pendX, xMovement) || wouldOverflow(pendY, yMovement))
        spillPhysical();
    pendX += xMovement;
    pendY += yMovement;
}

// Relative movement requested by the PC through CMD_AIM_MOVE. It shares the
// pending accumulator with onMouseMove(), so the loop's PASS_THROTTLE_MS flush
// emits both kinds of motion through the single HID mouse interface, and STOP
// is still handled before the next flush. Overflow takes the same spill path
// as physical movement instead of dropping counts.
static void queueAimMove(int16_t dx, int16_t dy) {
    if (dx > AIM_MOVE_MAX) dx = AIM_MOVE_MAX;
    else if (dx < -AIM_MOVE_MAX) dx = -AIM_MOVE_MAX;
    if (dy > AIM_MOVE_MAX) dy = AIM_MOVE_MAX;
    else if (dy < -AIM_MOVE_MAX) dy = -AIM_MOVE_MAX;
    if (dx == 0 && dy == 0) return;
    if (wouldOverflow(pendX, dx) || wouldOverflow(pendY, dy))
        spillPhysical();
    pendX += dx;
    pendY += dy;
}

void onScroll(int8_t scrollValue) {
    if (scrollValue) {
        lastPhysicalWheel = scrollValue;
        countEvent(physicalWheelReports);
    }
    if (wouldOverflow(pendZ, scrollValue)) spillPhysical();
    pendZ += scrollValue;
}

// Merge the physical mouse and the bot on the one HID mouse interface.
//
// HID-Project keeps a single button mask, so both sides must go through this
// arbitration instead of calling Mouse.press()/release() independently:
//
//   * the bot presses LMB only while the user is NOT already holding it;
//   * a physical LMB *release* is not forwarded while the bot still wants the
//     button down (the bot keeps its click), and a bot release is not sent
//     while the user still holds the button;
//   * every other button and the movement/wheel path are forwarded unchanged.
//
// Net effect: the bot can only ADD a click; it can never cancel a hold, drag,
// selection or any other button state of the real mouse.
static bool usbBusRunning() {
    return usbHostReady && (Usb.getUsbTaskState() & USB_STATE_MASK) == USB_STATE_RUNNING;
}

static bool mouseConnected() {
    return Hid.isReady() && !Hid.pollFault() && usbBusRunning();
}

static bool physFresh() {
    return mouseConnected() && physButtonsMs != 0 &&
           (uint32_t)(millis() - physButtonsMs) <= (uint32_t)PHYS_STALE_MS;
}

static inline bool userHoldsLmb() {
    return mouseConnected() && (physButtons & HS_BTN_LEFT) != 0;
}

static_assert(HS_BTN_LEFT == MOUSE_LEFT && HS_BTN_RIGHT == MOUSE_RIGHT &&
              HS_BTN_MIDDLE == MOUSE_MIDDLE && HS_BTN_PREV == MOUSE_PREV &&
              HS_BTN_NEXT == MOUSE_NEXT, "Physical and output button maps must match");

static void forwardPhysicalEdge(uint8_t bit, bool down) {
    if (bit == HS_BTN_LEFT) {
        if (down) { if (!botLmb) Mouse.press(MOUSE_LEFT); }
        else      { if (!botLmb) Mouse.release(MOUSE_LEFT); }
        return;
    }
    if (down) Mouse.press(bit);
    else Mouse.release(bit);
}

// Called from the report parser with the raw button byte of every mouse report.
void onButtonMask(uint16_t mask) {
    uint8_t m = (uint8_t)(mask & 0xFF);
    uint8_t changed = (uint8_t)(m ^ physButtons);
    physButtons = m;
    physicalButtonsSeen |= m & standardPhysicalButtons;
    physButtonsMs = millis();          // the mask is only as good as its age
    if (!changed) return;
    for (uint8_t i = 0, bit = 1; i < 5; ++i, bit <<= 1) {
        if (!(changed & bit)) continue;
        forwardPhysicalEdge(bit, (m & bit) != 0);
        // Observation only. Never suppress a genuine edge or count changes
        // from the application as physical switch behaviour.
        if (edgeSeen & bit) {
            const uint32_t age = physButtonsMs - lastEdgeMs[i];
            if (age <= 5) countEvent(rapidEdges);
            if (!(m & bit) && age >= 2000) countEvent(longHolds);
        }
        lastEdgeMs[i] = physButtonsMs;
        edgeSeen |= bit;
    }
}

static void botPress() {
    botLmb = true;
    if (!userHoldsLmb()) Mouse.press(MOUSE_LEFT);
}

static void botRelease() {
    botLmb = false;
    if (!userHoldsLmb()) Mouse.release(MOUSE_LEFT);
}

// Kept for completeness (a sketch may want per-button edge events).
void onButtonDown(uint16_t buttonId) { (void)buttonId; }
void onButtonUp(uint16_t buttonId) { (void)buttonId; }

// --- RawHID command handling ---

static uint16_t clampTiming(uint16_t v) {
    if (v < 1)   v = 1;
    if (v > 254) v = 254;
    return v;
}

static uint8_t kByte(uint8_t i) {
    return (uint8_t)((AUTH_KEY >> (8 * i)) & 0xFF);
}

static uint8_t unxor(uint8_t b, uint8_t i) {
    return (uint8_t)(b ^ kByte(i & 3));
}

static void setTimingFromPayload(const uint8_t* body) {
    uint16_t dmin = clampTiming(body[0]);
    uint16_t dmax = clampTiming(body[1]);
    uint16_t hmin = clampTiming(body[2]);
    uint16_t hmax = clampTiming(body[3]);
    if (dmax <= dmin) dmax = dmin + 1;   // keep a valid range
    if (hmax <= hmin) hmax = hmin + 1;
    clkDelayMin = dmin; clkDelayMax = dmax;
    clkHoldMin  = hmin; clkHoldMax  = hmax;
}

// Answer CMD_PING. Both the PING and this PONG are PLAINTEXT frames carrying the
// public tag: the handshake has to work even when the PC and the board disagree
// about AUTH_KEY, otherwise a wrong key would look exactly like "no board" and
// the PONG's key fingerprint (below) is what lets the client say which is which.
static void stopTrigger();

static void replyHeader(uint8_t *out, uint8_t command) __attribute__((noinline));
static void replyHeader(uint8_t *out, uint8_t command) {
    for (uint8_t i = 0; i < 64; i++) out[i] = 0;
    out[0] = command;
    out[1] = PROTO_VERSION;
    out[2] = FIRMWARE_VERSION;
    out[4] = (uint8_t)(PUBLIC_TAG & 0xFF);
    out[5] = (uint8_t)((PUBLIC_TAG >> 8) & 0xFF);
    out[6] = (uint8_t)((PUBLIC_TAG >> 16) & 0xFF);
}

static inline bool sameNonce(const uint8_t *a, const uint8_t *b) {
    return a[0] == b[0] && a[1] == b[1] && a[2] == b[2] && a[3] == b[3];
}

// Only called once a frame with the proposed nonce has proved itself: the new
// client is real, so the old session and its replay guard are abandoned.
static void commitProvisionalSession() {
    nonceProvisional = false;
    stopTrigger();
    seqLast = 0;
    seqWindow = 0;
    seqSeen = false;
    // Re-seed the click-timing RNG from the client's nonce: the boot seed comes
    // from two analog pins plus micros(), and every press timing draws from it.
    rngState ^= ((uint32_t)sessionNonce[0]) | ((uint32_t)sessionNonce[1] << 8) |
                ((uint32_t)sessionNonce[2] << 16) | ((uint32_t)sessionNonce[3] << 24);
    rngState ^= micros();
    if (!rngState) rngState = 0xDEADBEEF;
}

// An unproven proposal expires by reverting, not by taking over: then a single
// unauthenticated PING can never cost an established client its session.
static void expireProvisionalSession() {
    if (!nonceProvisional || (uint32_t)(millis() - nonceGraceAt) <= NONCE_GRACE_MS)
        return;
    nonceProvisional = false;
    if (previousNonceValid) {
        memcpy(sessionNonce, previousNonce, sizeof(sessionNonce));
        previousNonceValid = false;
    }
}

static void sendPong(const uint8_t* pkt) {
    uint8_t out[64];
    uint32_t fp = keyFingerprint();
    // A PING flood must not turn into a PONG flood on the shared RawHID bus.
    // Real handshakes are hundreds of milliseconds apart, so 10 ms is invisible
    // to the client and stops a tight local loop.
    static uint32_t lastPongMs = 0;
    uint32_t nowMs = millis();
    if (lastPongMs && (uint32_t)(nowMs - lastPongMs) < 10) return;
    lastPongMs = nowMs;
    replyHeader(out, CMD_PONG);
    out[7] = 8;
    // nonce echo, verbatim, and remember it as a *proposal*: only a frame with
    // a valid MAC proves which client owns the session (see processPacket).
    out[8]  = pkt[8];
    out[9]  = pkt[9];
    out[10] = pkt[10];
    out[11] = pkt[11];
    expireProvisionalSession();
    if (!sameNonce(sessionNonce, pkt + 8)) {
        if (!nonceProvisional) {
            memcpy(previousNonce, sessionNonce, sizeof(previousNonce));
            previousNonceValid = true;
        }
        memcpy(sessionNonce, pkt + 8, sizeof(sessionNonce));
        nonceProvisional = true;
        nonceGraceAt = millis();
    }
    // fingerprint of the key this board was built with
    out[12] = (uint8_t)(fp & 0xFF);
    out[13] = (uint8_t)((fp >> 8) & 0xFF);
    out[14] = (uint8_t)((fp >> 16) & 0xFF);
    out[15] = (uint8_t)(buildId() & 0xFF);
    out[16] = (uint8_t)(buildId() >> 8);
    out[17] = (uint8_t)(BOARD_CAPS & 0xFF);
    out[18] = (uint8_t)((BOARD_CAPS >> 8) & 0xFF);
    out[19] = (uint8_t)((BOARD_CAPS >> 16) & 0xFF);
    out[20] = (uint8_t)((BOARD_CAPS >> 24) & 0xFF);
#ifdef PUPUE_BOARD_ID
    memcpy(out + 21, boardId, sizeof(boardId));
#endif
    RawHID.write(out, sizeof(out));
}

static inline uint32_t wireTag(const uint8_t* pkt) {
    return (uint32_t)pkt[4] | ((uint32_t)pkt[5] << 8) | ((uint32_t)pkt[6] << 16);
}

// --- report sampler (CMD_DIAG) ---------------------------------------------
// Streams the parser's per-length counters/samples back over the RawHID IN
// endpoint so the PC can show which frames the mouse interface emits and which
// of them are forwarded. Used by `python pupue.py --check-reports`.
// --- board-side trigger -----------------------------------------------------
// The PC only reports colour state; everything else is decided here.
#define TRG_TTL_DEFAULT_MS   400   // colour state expires -> treated as absent
#define TRG_INTERVAL_DEFAULT 150   // hold-mode repeat interval
#define TRG_JITTER_DEFAULT   20    // gaussian-ish jitter on the interval
#define TRG_MAX_PER_SEC      12    // hard cap (0 = unlimited)

static bool     trgEnabled = false;      // the board owns the trigger
static bool     trgColor = false;        // last reported colour state
static uint32_t trgColorMs = 0;          // when it was reported
static uint16_t trgTtlMs = TRG_TTL_DEFAULT_MS;
static bool     gateRequired = true;     // false == "always enabled"
static bool     trgHoldMode = false;     // false = one click per appearance
static bool     trgDryRun = false;       // schedule but never press
static uint16_t trgIntervalMs = TRG_INTERVAL_DEFAULT;
static uint16_t trgJitterMs = TRG_JITTER_DEFAULT;
static uint8_t  trgMaxPerSec = TRG_MAX_PER_SEC;
static uint8_t  trgPausePct = 0;         // 0..100: chance to skip one repeat
static bool     trgWasPresent = false;
static uint32_t trgNextAtMs = 0;
static uint32_t trgClicks = 0;
static uint32_t trgBlocked = 0;          // clicks refused by the cap / gate / pause
static uint32_t rateLastMs = 0;          // last granted click, sliding rate window

static inline bool gateHeld() {
    if (!gateRequired) return true;
    return mouseConnected() && gateBit < 8 && ((physButtons >> gateBit) & 1) != 0;
}

static bool boardInputAllowed(uint32_t now) {
    return trgEnabled && trgColor && gateHeld() &&
           (uint32_t)(now - trgColorMs) <= (uint32_t)trgTtlMs;
}

static bool directInputAllowed() {
    return trgEnabled && !trgDryRun && gateHeld();
}

// Humanisation that has to live on the board: with board_trigger on, the PC
// never decides about a click, so a pause chance kept on the PC would be a dead
// setting. One draw in a hundred, no state to carry.
static inline bool rollPause() {
    if (!trgPausePct) return false;
    return (xrng() % 100u) < (uint32_t)trgPausePct;
}

static bool rateAllows(uint32_t now) {
    // Sliding minimum spacing instead of a per-second bucket: a bucket lets a
    // whole second's budget fire in one burst and doubles up across the
    // boundary. 1000/limit spacing cannot exceed the limit in any 1 s window.
    if (!trgMaxPerSec) return true;
    const uint32_t gap = 1000UL / trgMaxPerSec;
    if (rateLastMs && (uint32_t)(now - rateLastMs) < gap) return false;
    rateLastMs = now;
    return true;
}

// jitter for the hold-mode interval: average of two uniform draws gives a
// triangular (bell-ish) distribution without any floating point
static uint16_t jitteredInterval() {
    uint16_t base = trgIntervalMs;
    const int32_t floorMs = (int32_t)minClickIntervalMs();
    if (trgJitterMs == 0) return base < floorMs ? (uint16_t)floorMs : base;
    int32_t lo = (int32_t)base - (int32_t)trgJitterMs;
    if (lo < 0) lo = 0;
    int32_t span = 2 * (int32_t)trgJitterMs;
    int32_t a = (int32_t)randRange(0, span + 1);
    int32_t b = (int32_t)randRange(0, span + 1);
    int32_t val = lo + (a + b) / 2;
    if (val < floorMs) val = floorMs;
    if (val > 60000) val = 60000;
    return (uint16_t)val;
}

static void requestClick(bool dryRun) {
    uint32_t now = micros();
    if (clickPending || clickHolding ||
        clickInCooldown(now)) {
        // Board-side refused-click counter: the PC can compare it with
        // trgClicks (accepted requests) in STATS[25..28].
        if (trgBlocked < 0xFFFFFFFFUL) trgBlocked++;
        return;
    }
    clickDryRun = dryRun;
    clickBoardControlled = true;
    // Timing runs on micros(): millis() quantises every draw to a whole
    // millisecond, which turns a 3..6 ms delay into 3 or 4 visible steps.
    lastDrawnDelayMs = (uint16_t)randRange(clkDelayMin, clkDelayMax);
    clickAtUs = now + (uint32_t)lastDrawnDelayMs * 1000UL;
    clickPending = true;
    trgClicks++;
}

// One tick of the board-side trigger: gate -> colour -> rate -> mode.
static void triggerTick() {
    if (!trgEnabled) return;
    uint32_t now = millis();

    // Releasing the gate (or an explicit absent report, handled in
    // updateTriggerObservation) ends the current appearance. A TTL lapse does
    // not: it only suspends action. Keeping trgWasPresent latched across an
    // expiry is what stops a late refresh of the same continuous colour from
    // being counted as a fresh rising edge in edge mode (F-03).
    if (!gateHeld() || !trgColor) trgWasPresent = false;
    if (!boardInputAllowed(now)) {
        // A new acquisition must fire at once, not when the previous burst's
        // interval happens to expire: without this the first shot after
        // re-acquiring a target could be up to one full interval late.
        trgNextAtMs = 0;
        return;
    }

    if (trgHoldMode) {
        if ((int32_t)(now - trgNextAtMs) < 0) return;
        if (!rateAllows(now)) {
            trgBlocked++;
            // Keep the same lifecycle floor even when the rate limiter
            // refuses this tick, so a stored interval that predates a timing
            // change can never schedule a repeat that requestClick drops.
            trgNextAtMs = now + jitteredInterval();
            return;
        }
        if (rollPause()) {
            // humanisation: this repeat is skipped, the rhythm carries on
            trgBlocked++;
            trgNextAtMs = now + jitteredInterval();
            return;
        }
        trgWasPresent = true;
        trgNextAtMs = now + jitteredInterval();
        requestClick(trgDryRun);
    } else {
        if (trgWasPresent) return;          // edge: only on a new appearance
        trgWasPresent = true;
        if (!rateAllows(now)) {
            trgBlocked++;
            return;
        }
        if (rollPause()) {
            trgBlocked++;
            return;
        }
        requestClick(trgDryRun);
    }
}

static void cancelClick() {
    clickPending = false;
    if (clickHolding) startClickCooldown(micros());
    clickHolding = false;
    clickDryRun = false;
    clickBoardControlled = false;
    if (botLmb) botRelease();
}

static void stopTrigger() {
    trgEnabled = false;
    trgColor = false;
    trgWasPresent = false;
    trgNextAtMs = 0;
    rateLastMs = 0;
    cancelClick();
}

static void updateTriggerObservation(bool present, uint16_t ttl) {
    if (!trgEnabled) return;
    uint32_t now = millis();
    const bool allowed = boardInputAllowed(now);
    const bool gate = gateHeld();
    // An explicit "colour gone" or a released gate ends the appearance, so the
    // next present is a new rising edge. A present refresh arriving after the
    // TTL lapsed is NOT an absence: by itself it must not clear trgWasPresent,
    // or edge mode would click again for one uninterrupted colour (F-03).
    // STOP/disarm and a new session clear the latch in stopTrigger().
    if (!present || !gate) {
        if (clickBoardControlled) cancelClick();
        trgWasPresent = false;
        trgNextAtMs = 0;
    } else if (!allowed) {
        // First observation of an appearance, or the old state had lapsed (for
        // example the TTL expired before this refresh arrived). A new
        // observation after a pause cannot revive the old scheduled action, but
        // it must not erase the edge latch either: the next tick decides what
        // is left to do.
        if (clickBoardControlled) cancelClick();
        trgNextAtMs = 0;
    }
    trgColor = present;
    trgColorMs = now;
    if (ttl >= 50 && ttl <= 5000) trgTtlMs = ttl;
}

static void setTriggerDryRun(bool dryRun) {
    if (dryRun && !trgDryRun) cancelClick();
    trgDryRun = dryRun;
}

static void resetMouseState() {
    Mou.resetLearner(true);
    edgeSeen = 0;
    physButtons = 0;
    physButtonsMs = 0;
    pendX = pendY = pendZ = 0;
    stopTrigger();
    Mouse.releaseAll();
}

static void checkMouseConnection() {
    const bool running = usbBusRunning();
    const bool connected = mouseConnected();
    if (usbBusWasRunning && !running) countEvent(usbBusDisconnects);
    usbBusWasRunning = running;
    if (!mouseWasConnected && connected) Mou.startBootstrap();
    if (mouseWasConnected && !connected) {
        countEvent(mouseDisconnects);
        resetMouseState();
    }
    mouseWasConnected = connected;
}

// --- EEPROM persistence -----------------------------------------------------
#define EE_MAGIC 0x50
#define EE_VERSION 3
static constexpr uint8_t eeLegacyVersion = 1;
static constexpr uint8_t eeLegacySize = 18;
static constexpr uint8_t eeV2Version = 2;
static constexpr uint8_t eeV2RecordSize = 21;
static constexpr uint8_t eeV2GenerationOffset = 16;
static constexpr uint8_t eeV2CrcOffset = 18;
static constexpr uint8_t eeV2CommitOffset = 20;
// Current (v3) record: 22 bytes. Bytes 0..15 repeat the v1/v2 fields.
//   0 magic 0x50 | 1 version 3 | 2 delay min-1 | 3 delay window
//   4 hold min-1 | 5 hold window | 6 gate button bit | 7 flags
//   8..9 hold interval ms LE | 10..11 jitter ms LE | 12 max clicks/s
//   13..14 colour TTL ms LE | 15 pinned report length (0 = auto)
//   16 pause chance, percent 0..100  (new in v3)
//   17..18 generation LE | 19..20 CRC-16/CCITT-FALSE over bytes 0..18
//   21 commit marker 0xA5
static constexpr uint8_t eeRecordSize = 22;
static constexpr uint8_t eePauseOffset = 16;
static constexpr uint8_t eeGenerationOffset = 17;
static constexpr uint8_t eeCrcOffset = 19;
static constexpr uint8_t eeCommitOffset = 21;
static constexpr uint8_t eeCommitted = 0xA5;
static constexpr uint8_t eeSlotA = 2;
static constexpr uint8_t eeSlotB = 3;
// v1 stays at 0..17 and both v2 slots at 18..59. v3 gets its own two slots
// after the fault journal (86..125): writing v3 can then never invalidate the
// last good v2 record before the new v3 commit marker is written. Address 0
// also stays untouched for an older firmware restored from backup.
static constexpr uint8_t eeV2SlotBase = eeLegacySize;
static constexpr uint8_t eeV3SlotAddress = 126;
static_assert(eeV3SlotAddress >= 86 + 8 * 5, "v3 policy overlaps the fault journal");
static_assert(eeV3SlotAddress + 2 * eeRecordSize <= 1024, "v3 policy exceeds EEPROM");

static uint16_t readLe16(const uint8_t *p) {
    return (uint16_t)p[0] | ((uint16_t)p[1] << 8);
}

static void writeLe16(uint8_t *p, uint16_t value) {
    p[0] = (uint8_t)value;
    p[1] = (uint8_t)(value >> 8);
}

// CRC-16/CCITT-FALSE over the policy block: a corrupted EEPROM must not turn
// into strange timings or a wrong gate button.
static uint16_t eeCrc16(const uint8_t *p, uint8_t n) {
    uint16_t crc = 0xFFFF;
    for (uint8_t i = 0; i < n; i++) {
        crc ^= (uint16_t)p[i] << 8;
        for (uint8_t b = 0; b < 8; b++) {
            crc = (crc & 0x8000) ? (uint16_t)((crc << 1) ^ 0x1021)
                                 : (uint16_t)(crc << 1);
        }
    }
    return crc;
}

// Fault journal: EEPROM 86..125 after identity and policy. Sequence numbers
// map to slots, so a failed write cannot damage the latest committed slot.
enum FaultCode : uint8_t { WATCHDOG_RESET = 1, LOW_VOLTAGE, INIT_FAILED,
                           HOST_ERROR, HOST_RESTARTED, SAFE_START };
static uint8_t journalAddress(uint16_t sequence) {
    return 86 + (sequence & 7) * 5;
}

static void readJournal() {
    uint8_t record[5];
    memset(journalEvents, 0, sizeof(journalEvents));
    journalSequence = 0;
    journalCount = 0;
    for (uint8_t slot = 0; slot < 8; ++slot) {
        EEPROM.get(journalAddress(slot), record);
        const uint16_t sequence = readLe16(record);
        if (!record[2] || record[2] > SAFE_START || (sequence & 7) != slot ||
            readLe16(record + 3) != eeCrc16(record, 3)) continue;
        if (!journalCount || (int16_t)(sequence - journalSequence) > 0) journalSequence = sequence;
        journalEvents[slot] = record[2];
        ++journalCount;
    }
}

static void logFault(uint8_t event) {
    // At most one occurrence of each fault type per boot, even if a damaged
    // shield keeps failing enumeration. Byte 2 doubles as the commit marker.
    const uint8_t mask = _BV(event);
    if (journalWritten & mask) return;
    journalWritten |= mask;
    const uint16_t next = journalSequence + 1;
    const uint8_t addr = journalAddress(next);
    uint8_t record[5];
    writeLe16(record, next);
    record[2] = event;
    writeLe16(record + 3, eeCrc16(record, 3));
    EEPROM.update(addr + 2, 0);
    if (EEPROM.read(addr + 2)) { eepromFault = true; return; }
    for (uint8_t i = 0; i < 5; ++i)
        if (i != 2) EEPROM.update(addr + i, record[i]);
    EEPROM.update(addr + 2, event);
    uint8_t check[5];
    EEPROM.get(addr, check);
    if (memcmp(record, check, 5)) { eepromFault = true; return; }
    if (!journalEvents[next & 7]) ++journalCount;
    journalEvents[next & 7] = event;
    journalSequence = next;
}

static void beginBootHealth() {
    const uint16_t previous = bootGuard;
    if (!(bootResetFlags & (_BV(PORF) | _BV(EXTRF) | _BV(BORF))) &&
        previous >= 0xD310 && previous <= 0xD313)
        crashStreak = previous == 0xD313 ? 3 : (previous - 0xD310) + 1;
    else crashStreak = (bootResetFlags & _BV(WDRF)) ? 1 : 0;
    safeBoot = crashStreak >= 3;
    bootGuard = 0xD310 + crashStreak;
    readJournal();
    if (safeBoot && previous == 0xD313) return; // avoid writes in a persistent reset loop
    if (bootResetFlags & _BV(WDRF)) logFault(WATCHDOG_RESET);
    if (bootResetFlags & _BV(BORF)) logFault(LOW_VOLTAGE);
    if (safeBoot) logFault(SAFE_START);
}

#ifdef PUPUE_BOARD_ID
// This installation identifier occupies its own EEPROM region. It is not a
// USB serial number or an authentication secret. It survives flash-only updates.
static constexpr uint8_t eeBoardAddress = 64;
static constexpr uint8_t eeBoardSize = 22;
static constexpr uint8_t eeBoardCommit = eeBoardSize - 1;

static bool validBoardId(const uint8_t *id) {
    uint8_t anyBit = 0;
    uint8_t commonBits = 0xFF;
    for (uint8_t i = 0; i < boardIdSize; ++i) {
        anyBit |= id[i];
        commonBits &= id[i];
    }
    return anyBit != 0 && commonBits != 0xFF;
}

static bool readBoardId() {
    uint8_t record[eeBoardSize];
    EEPROM.get(eeBoardAddress, record);
    if (record[eeBoardCommit] != eeCommitted || record[0] != 'P' ||
            record[1] != 'I' || record[2] != 1 ||
            eeCrc16(record, 19) != readLe16(record + 19) || !validBoardId(record + 3)) {
        memset(boardId, 0, sizeof(boardId));
        return false;
    }
    memcpy(boardId, record + 3, sizeof(boardId));
    return true;
}

static void registerBoard(const uint8_t *newId) {
    if (trgEnabled || clickPending || clickHolding || validBoardId(boardId) || !validBoardId(newId)) return;
    uint8_t record[eeBoardSize] = {'P', 'I', 1};
    memcpy(record + 3, newId, sizeof(boardId));
    writeLe16(record + 19, eeCrc16(record, 19));
    EEPROM.update(eeBoardAddress + eeBoardCommit, 0);
    if (EEPROM.read(eeBoardAddress + eeBoardCommit) != 0) { eepromFault = true; return; }
    for (uint8_t i = 0; i < eeBoardCommit; ++i) EEPROM.update(eeBoardAddress + i, record[i]);
    EEPROM.update(eeBoardAddress + eeBoardCommit, eeCommitted);
    if (!readBoardId() || memcmp(boardId, newId, boardIdSize)) eepromFault = true;
}
#endif

static bool policyFieldsValid(const uint8_t *buf) {
    const uint16_t interval = readLe16(buf + 8);
    const uint16_t ttl = readLe16(buf + 13);
    return (uint16_t)buf[2] + buf[3] + 2 <= 255 &&
           (uint16_t)buf[4] + buf[5] + 2 <= 255 &&
           buf[6] <= 31 && (buf[7] & 0xF8) == 0 &&
           interval >= 1 && interval <= 60000 && readLe16(buf + 10) <= 5000 &&
           ttl >= 50 && ttl <= 5000 && Mou.validPolicy(buf[15]);
}

static bool policyFieldsValidV3(const uint8_t *buf) {
    return buf[1] == EE_VERSION && buf[eePauseOffset] <= 100 && policyFieldsValid(buf);
}

static uint8_t eeSlotAddress(uint8_t slot) {
    // v3 lives after the fault journal (86..125), away from v1/v2 slots.
    return eeV3SlotAddress + (slot - eeSlotA) * eeRecordSize;
}

static uint8_t eeV2SlotAddress(uint8_t slot) {
    return eeV2SlotBase + (slot - eeSlotA) * eeV2RecordSize;
}

static bool readPolicySlot(uint8_t slot, uint8_t (&buf)[eeRecordSize]) {
    EEPROM.get(eeSlotAddress(slot), buf);
    return buf[eeCommitOffset] == eeCommitted && buf[0] == EE_MAGIC &&
           policyFieldsValidV3(buf) &&
           eeCrc16(buf, eeCrcOffset) == readLe16(buf + eeCrcOffset);
}

static bool readV2PolicySlot(uint8_t slot, uint8_t (&buf)[eeV2RecordSize]) {
    EEPROM.get(eeV2SlotAddress(slot), buf);
    return buf[eeV2CommitOffset] == eeCommitted && buf[0] == EE_MAGIC &&
           buf[1] == eeV2Version && policyFieldsValid(buf) &&
           eeCrc16(buf, eeV2CrcOffset) == readLe16(buf + eeV2CrcOffset);
}

static uint8_t newestPolicySlot(uint8_t (&buf)[eeRecordSize]) {
    uint8_t alternate[eeRecordSize];
    const bool slotAValid = readPolicySlot(eeSlotA, buf);
    const bool slotBValid = readPolicySlot(eeSlotB, alternate);
    if (slotBValid) {
        const uint16_t difference = (uint16_t)(readLe16(alternate + eeGenerationOffset) -
                                               readLe16(buf + eeGenerationOffset));
        // Unsigned distance keeps two successive generations ordered at wrap.
        if (!slotAValid || (difference != 0 && difference < 0x8000)) {
            memcpy(buf, alternate, sizeof(buf));
            return eeSlotB;
        }
    }
    return slotAValid ? eeSlotA : 0;
}

static uint8_t newestV2PolicySlot(uint8_t (&buf)[eeV2RecordSize]) {
    uint8_t alternate[eeV2RecordSize];
    const bool slotAValid = readV2PolicySlot(eeSlotA, buf);
    const bool slotBValid = readV2PolicySlot(eeSlotB, alternate);
    if (slotBValid) {
        const uint16_t difference = (uint16_t)(readLe16(alternate + eeV2GenerationOffset) -
                                               readLe16(buf + eeV2GenerationOffset));
        if (!slotAValid || (difference != 0 && difference < 0x8000)) {
            memcpy(buf, alternate, sizeof(buf));
            return eeSlotB;
        }
    }
    return slotAValid ? eeSlotA : 0;
}

static void applyPolicyFields(const uint8_t *buf) {
    clkDelayMin = (uint16_t)buf[2] + 1;
    clkDelayMax = clkDelayMin + 1 + buf[3];
    clkHoldMin = (uint16_t)buf[4] + 1;
    clkHoldMax = clkHoldMin + 1 + buf[5];
    gateBit = buf[6];
    gateRequired = (buf[7] & 0x01) != 0;
    trgHoldMode = (buf[7] & 0x02) != 0;
    setTriggerDryRun((buf[7] & 0x04) != 0);
    trgIntervalMs = readLe16(buf + 8);
    trgJitterMs = readLe16(buf + 10);
    trgMaxPerSec = buf[12];
    rateLastMs = 0;
    trgTtlMs = readLe16(buf + 13);
    Mou.setPinnedLen(buf[15]);
}

static void applyPolicy(const uint8_t *buf) {
    applyPolicyFields(buf);
    trgPausePct = buf[eePauseOffset] > 100 ? 100 : buf[eePauseOffset];
}

static void loadPolicyFromEeprom() {
    stopTrigger();
    eePolicyValid = false;
    eePolicyGeneration = 0;

    // Preferred: current v3 record with pause chance.
    uint8_t record[eeRecordSize] = {};
    eePolicySource = newestPolicySlot(record);
    if (eePolicySource) {
        eePolicyGeneration = readLe16(record + eeGenerationOffset);
        applyPolicy(record);
        eePolicyValid = true;
        return;
    }

    // Migration: read v2 records from their original slots, pause defaults to 0.
    uint8_t v2[eeV2RecordSize] = {};
    const uint8_t v2Source = newestV2PolicySlot(v2);
    if (v2Source) {
        eePolicySource = v2Source;
        eePolicyGeneration = readLe16(v2 + eeV2GenerationOffset);
        applyPolicyFields(v2);
        trgPausePct = 0;
        eePolicyValid = true;
        return;
    }

    // Oldest v1 record at address 0 (no generation, no pause).
    uint8_t legacy[eeLegacySize] = {};
    EEPROM.get(0, legacy);
    if (legacy[0] != EE_MAGIC || legacy[1] != eeLegacyVersion ||
            eeCrc16(legacy, 16) != readLe16(legacy + 16) || !policyFieldsValid(legacy)) {
        return;
    }
    applyPolicyFields(legacy);
    trgPausePct = 0;
    eePolicySource = 1;
    eePolicyGeneration = 0;
    eePolicyValid = true;
}

static void savePolicyToEeprom() {
    uint8_t buf[eeRecordSize] = {};
    buf[0] = EE_MAGIC;
    buf[1] = EE_VERSION;
    buf[2] = (uint8_t)((clkDelayMin > 255 ? 255 : clkDelayMin) - 1);
    uint16_t dwin = (uint16_t)(clkDelayMax - clkDelayMin - 1);
    buf[3] = (uint8_t)(dwin > 253 ? 253 : dwin);
    buf[4] = (uint8_t)((clkHoldMin > 255 ? 255 : clkHoldMin) - 1);
    uint16_t hwin = (uint16_t)(clkHoldMax - clkHoldMin - 1);
    buf[5] = (uint8_t)(hwin > 253 ? 253 : hwin);
    buf[6] = gateBit & 0x1F;
    buf[7] = (gateRequired ? 0x01 : 0) | (trgHoldMode ? 0x02 : 0) |
             (trgDryRun ? 0x04 : 0);
    writeLe16(buf + 8, trgIntervalMs);
    writeLe16(buf + 10, trgJitterMs);
    buf[12] = trgMaxPerSec;
    writeLe16(buf + 13, trgTtlMs);
    buf[15] = Mou.pinnedLen;
    buf[eePauseOffset] = trgPausePct > 100 ? 100 : trgPausePct;
    if (!policyFieldsValidV3(buf)) return;

    uint8_t saved[eeRecordSize];
    const uint8_t current = newestPolicySlot(saved);
    // bytes 2..16 now include the pause percentage as well.
    if (current && memcmp(saved + 2, buf + 2, 15) == 0) {
        eePolicySource = current;
        eePolicyGeneration = readLe16(saved + eeGenerationOffset);
        eePolicyValid = true;
        return;
    }
    const uint8_t target = current == eeSlotA ? eeSlotB : eeSlotA;
    const uint16_t generation = current
        ? (uint16_t)(readLe16(saved + eeGenerationOffset) + 1)
        : 1;
    writeLe16(buf + eeGenerationOffset, generation);
    writeLe16(buf + eeCrcOffset, eeCrc16(buf, eeCrcOffset));
    const uint8_t address = eeSlotAddress(target);
    EEPROM.update(address + eeCommitOffset, 0);
    if (EEPROM.read(address + eeCommitOffset) != 0) { eepromFault = true; return; }
    for (uint8_t i = 0; i < eeCommitOffset; ++i) EEPROM.update(address + i, buf[i]);
    EEPROM.update(address + eeCommitOffset, eeCommitted);
    if (!readPolicySlot(target, saved) || memcmp(buf, saved, eeCommitOffset)) {
        eepromFault = true;
        return;
    }
    countEvent(policyCommits);
    eePolicySource = target;
    eePolicyGeneration = generation;
    eePolicyValid = true;
}

static bool diagPending = false;
static uint32_t diagAtMs = 0;

static void sendDiagFrames() {
    uint8_t total = 0;
    for (uint8_t i = 0; i < RPT_MAX_TRACKED_LEN; i++) {
        if (Mou.lenVotes[i] > 0) total++;
    }
    if (total == 0) total = 1;          // always at least the summary frame

    uint8_t index = 0;
    for (uint8_t len = 0; len < RPT_MAX_TRACKED_LEN; len++) {
        if (Mou.lenVotes[len] == 0) continue;
        uint8_t out[64];
        replyHeader(out, CMD_DIAG_DATA);
        out[8] = len;
        out[9] = (uint8_t)(Mou.lenVotes[len] & 0xFF);
        out[10] = (uint8_t)(Mou.lenVotes[len] >> 8);
        uint8_t flags = 0;
        if (len == Mou.activeLength()) flags |= 0x01;
        else flags |= 0x02;
        if ((Mou.trustedMask >> len) & 1) flags |= 0x04;
        out[11] = flags;
        out[12] = index;
        out[13] = total;
        for (uint8_t i = 0; i < RPT_SAMPLE_BYTES; i++) {
            out[14 + i] = Mou.lenFirst[len][i];
            out[20 + i] = Mou.lenLast[len][i];
        }
        out[26] = (uint8_t)(Mou.totalReports > 255 ? 255 : Mou.totalReports);
        RawHID.write(out, sizeof(out));
        index++;
        delay(2);                    // give the host time to drain the endpoint
    }

    // summary frame: the exact total, so "board saw nothing" is distinguishable
    // from "board did not answer"
    uint8_t sum[64];
    replyHeader(sum, CMD_DIAG_DATA);
    sum[8] = RPT_SUMMARY_LEN;
    sum[9] = (uint8_t)(Mou.totalReports & 0xFF);
    sum[10] = (uint8_t)(Mou.totalReports >> 8);
    sum[11] = (Mou.droppedReports > 0) ? 0x02 : 0x00;
    sum[12] = index;
    sum[13] = total;
    sum[26] = (uint8_t)(Mou.totalReports > 255 ? 255 : Mou.totalReports);
    RawHID.write(sum, sizeof(sum));
    delay(2);
}

static void sendStatsFrame() {
    uint8_t out[64];
    replyHeader(out, CMD_STATS_DATA);
    out[8] = (uint8_t)(clickCount & 0xFF);
    out[9] = (uint8_t)(clickCount >> 8);
    out[10] = (uint8_t)(Mou.droppedReports & 0xFF);
    out[11] = (uint8_t)(Mou.droppedReports >> 8);
    uint8_t active = Mou.activeLength();
    out[12] = active ? active : 0xFF;
    out[13] = Mou.pinnedLen ? Mou.pinnedLen : 0xFF;
    out[14] = (uint8_t)(lastDrawnDelayMs & 0xFF);
    out[15] = (uint8_t)(lastDrawnDelayMs >> 8);
    out[16] = (uint8_t)(lastDrawnHoldMs & 0xFF);
    out[17] = (uint8_t)(lastDrawnHoldMs >> 8);
    out[18] = (uint8_t)(Mou.trustedMask & 0xFF);
    out[19] = (uint8_t)(Mou.trustedMask >> 8);
    out[20] = (uint8_t)(Mou.totalReports & 0xFF);
    out[21] = (uint8_t)(Mou.totalReports >> 8);
    out[22] = clickHolding ? 2 : (clickPending ? 1 : 0);
    // board-side trigger state (protocol v4): what it decided on its own
    uint8_t tf = 0;
    if (trgEnabled) tf |= 0x01;
    if (trgColor && (uint32_t)(millis() - trgColorMs) <= (uint32_t)trgTtlMs) {
        tf |= 0x02;
    }
    if (gateHeld()) tf |= 0x04;
    if (trgHoldMode) tf |= 0x08;
    if (trgDryRun) tf |= 0x10;
    out[23] = tf;
    out[24] = gateBit;
    out[25] = (uint8_t)(trgClicks & 0xFF);
    out[26] = (uint8_t)((trgClicks >> 8) & 0xFF);
    out[27] = (uint8_t)(trgBlocked & 0xFF);
    out[28] = (uint8_t)((trgBlocked >> 8) & 0xFF);
    out[29] = (uint8_t)(trgIntervalMs & 0xFF);
    out[30] = (uint8_t)(trgIntervalMs >> 8);
    out[31] = trgMaxPerSec;
    out[32] = (uint8_t)(cmdLocked & 0xFF);
    out[33] = (uint8_t)(cmdLocked >> 8);
    out[34] = (uint8_t)(sessionNonce[0] ^ sessionNonce[1] ^
                        sessionNonce[2] ^ sessionNonce[3]);
    out[35] = trgPausePct;
    out[36] = physFresh() ? 1 : 0;    // 0 = physical button mask is stale
    out[37] = 1;    // version of the read-only health extension
    out[38] = bootResetFlags;
    out[39] = (usbHostReady ? 0x01 : 0) | (usbBusRunning() ? 0x02 : 0) |
              (mouseConnected() ? 0x04 : 0);
    writeLe16(out + 40, usbBusDisconnects);
    writeLe16(out + 42, mouseDisconnects);
    writeLe16(out + 44, physButtons & standardPhysicalButtons);
    out[46] = (uint8_t)lastPhysicalWheel;
    writeLe16(out + 47, physicalWheelReports);
    writeLe16(out + 49, physicalButtonsSeen);
    out[51] = eePolicySource;
    writeLe16(out + 52, eePolicyGeneration);
    // Independent extension, zero on older v6 firmware. Keep the existing
    // health marker and offsets intact for deployed clients.
    out[54] = 1;
#ifdef __AVR__
    sampleRamGap();
    writeLe16(out + 55, (uintptr_t)&__data_load_end);
    writeLe16(out + 57, (uintptr_t)&__heap_start - RAMSTART);
    writeLe16(out + 59, minFreeRam);
#endif
    writeLe16(out + 61, Mou.malformedReports);
    out[63] = hostTimeouts;
    RawHID.write(out, sizeof(out));
}

static void sendSelfTestFrame() {
    uint8_t out[64];
    replyHeader(out, CMD_SELFTEST_DATA);
    uint8_t flags = 0;
    if (usbHostReady) flags |= 0x01;
    if (eePolicyValid) flags |= 0x02;
#ifdef ENABLE_WDT
    flags |= 0x04;
#endif
    if (rawHidReady) flags |= 0x08;
    out[8] = flags;
    out[9] = EE_MAGIC;
    out[10] = EE_VERSION;
    out[11] = (uint8_t)(buildId() & 0xFF);
    out[12] = (uint8_t)(buildId() >> 8);
    out[13] = trgEnabled ? 1 : 0;
    out[14] = (uint8_t)(clickCount & 0xFF);
    out[15] = (uint8_t)(clickCount >> 8);
    out[16] = 1; // optional downstream identity and observed layout extension
    if (mouseConnected()) {
        out[17] = 1;
        writeLe16(out + 18, Hid.vendor());
        writeLe16(out + 20, Hid.product());
        out[22] = Hid.intervalMs();
        const uint8_t active = Mou.activeLength();
        out[23] = active;
        out[24] = Mou.lastLen;
        // This is the parser's layout, not a decoded vendor descriptor.
        if (active && Mou.lenVotes[active])
            out[25] = active >= 6 ? 3 : (active >= 4 ? 2 : 1);
    }
    sampleRamGap();
    out[26] = 1; // optional sampled stack depth, independent of mouse presence
    writeLe16(out + 27, peakStackBytes);
    out[29] = 1;
    out[30] = (uint8_t)safeBoot | (eepromFault << 1) | (hostRecovering << 2);
    out[31] = crashStreak;
    writeLe16(out + 32, hostRetries);
    writeLe16(out + 34, journalSequence);
    writeLe16(out + 36, policyCommits);
    out[38] = journalCount;
    for (uint8_t i = 0, pos = 39; i < 8; ++i) {
        const uint8_t event = journalEvents[(journalSequence - i) & 7];
        if (event) out[pos++] = event;
    }
    writeLe16(out + 47, rapidEdges);
    writeLe16(out + 49, longHolds);
    out[51] = 1; // optional input health extension
    out[52] = (uint8_t)mouseOnly;
    if (out[17]) out[52] |= Mou.layoutLength ? 2 : 4;
    out[53] = Hid.lastError;
    writeLe16(out + 54, Hid.pollErrors);
    writeLe16(out + 56, Mou.learningDrops);
    writeLe16(out + 58, Mou.otherDrops);
    writeLe16(out + 60, Mou.pinnedDrops);
    out[62] = wakeCount;
    out[63] = motionOverflows;
    RawHID.write(out, sizeof(out));
}

static void diagTick() {
    if (!diagPending) return;
    if ((int32_t)(millis() - diagAtMs) < 0) return;
    diagPending = false;
    sendDiagFrames();
}

static bool validPayloadLength(uint8_t cmd, uint8_t length) {
    if (length > maxPayloadSize) return false;
    switch (cmd) {
        case CMD_SET_TIMING: return length >= 4;
        case CMD_DIAG:
        case CMD_TRIGGER_STATE: return length >= 3;
        case CMD_FRAME_POLICY: return length >= 1;
        case CMD_SET_GATE: return length >= 9;
        case CMD_AIM_MOVE: return length >= 4;
#ifdef PUPUE_BOARD_ID
        case CMD_BOARD_REGISTER: return length == boardIdSize;
#endif
        case CMD_CLICK:
        case CMD_STATS:
        case CMD_TRIGGER_STOP:
        case CMD_SAVE:
        case CMD_LOAD:
        case CMD_SELFTEST:
        case CMD_NOISE: return true;
        default: return false;
    }
}

static uint16_t readBigEndian16(const uint8_t* bytes) {
    return ((uint16_t)bytes[0] << 8) | bytes[1];
}

static void processPacket(const uint8_t (&pkt)[sizeof(rawhidData)]) {
    sampleRamGap();
    // --- unauthenticated handshake (plaintext, checked before anything else)
    if (pkt[0] == CMD_PING) {
        if (wireTag(pkt) != PUBLIC_TAG) return;
        // A public discovery request only *proposes* a session; it cannot stop
        // an authenticated one (see sendPong / the nonce grace window).
        sendPong(pkt);
        return;
    }
    // An unclaimed proposal must not linger: after the grace window the board
    // behaves as if that client had connected and abandoned the session.
    expireProvisionalSession();

    // --- authenticated commands (protocol v4: 40-bit MAC + session nonce) ---
    uint8_t  cmd   = unxor(pkt[0], 0);
    uint8_t  param = unxor(pkt[1], 1);
    uint16_t seq   = ((uint16_t)unxor(pkt[2], 2) << 8) | unxor(pkt[3], 3);
    uint8_t  len   = unxor(pkt[9], 0);
    if (!validPayloadLength(cmd, len)) return;

    uint8_t body[maxPayloadSize];
    for (uint8_t i = 0; i < len; i++) body[i] = unxor(pkt[reportHeaderSize + i], i);

    uint64_t expected = mac40(cmd, param, seq, body, len, NULL, sessionNonce);
    padInit(seq, 4);
    uint64_t wire = 0;
    for (uint8_t i = 0; i < 5; i++) {
        wire |= ((uint64_t)(uint8_t)(pkt[4 + i] ^ padNext())) << (8 * i);
    }
    bool proven = (wire == expected);
    if (!proven && previousNonceValid) {
        // The PING that proposed this session may have come from any local
        // process. A frame that authenticates with the previous nonce proves
        // the real client was there first, so it takes its session back.
        expected = mac40(cmd, param, seq, body, len, NULL, previousNonce);
        proven = (wire == expected);
        if (proven) {
            memcpy(sessionNonce, previousNonce, sizeof(sessionNonce));
            previousNonceValid = false;
            nonceProvisional = false;
        }
    }
    if (!proven) return;                        // foreign client / wrong session
    if (nonceProvisional) {                     // the proposal proved itself
        commitProvisionalSession();
        // commit() already reset the replay guard, so this frame is the first
        // of the new session and is accepted below.
    } else if (previousNonceValid) {
        // A frame with the current nonce proves the new client, even when the
        // previous one is still in its grace window.
        previousNonceValid = false;
    }

    // Replay guard: a 32-frame sliding window.  seqLast is the highest
    // sequence accepted so far; bit k of seqWindow means "seqLast - k was
    // already accepted" (bit 0 is seqLast itself).  A frame ahead of seqLast
    // is new by definition.  A frame at or behind seqLast is accepted only
    // while it is still inside the window and its bit is clear, so a delayed
    // frame is not mistaken for a replay.  An exact duplicate has bit 0 set,
    // and anything older than 32 frames is outside the window.
    if (!seqSeen) {
        seqWindow = 1u;
        seqLast = seq;
        seqSeen = true;
    } else {
        int16_t delta = (int16_t)(seq - seqLast);
        if (delta > 0) {
            // New high-water mark.  Skipped slots stay clear in the window,
            // so a late frame from the gap can still be accepted once.
            if (delta < 32) seqWindow = (seqWindow << delta) | 1u;
            else seqWindow = 1u;                     // large forward jump
            seqLast = seq;
        } else {
            uint16_t back = (uint16_t)(seqLast - seq);
            if (back >= 32 || ((seqWindow >> back) & 1u)) {
                return;
            }
            seqWindow |= (UINT32_C(1) << back);      // late, but not seen yet
        }
    }

    // --- command flood guard: a local process hammering the channel must not
    //     turn the board into a click machine. Everything except a stop/ping is
    //     ignored for a while, and the lockout is reported in the stats frame.
    static uint16_t cmdSec = 0;
    // uint16_t: the 400/s limit does not fit in a byte; a uint8_t would wrap
    // before the comparison and silently disable the flood guard.
    static uint16_t cmdCount = 0;
    static uint32_t cmdLockUntil = 0;
    uint32_t nowMs = millis();
    uint16_t sec = (uint16_t)(nowMs / 1000);
    if (sec != cmdSec) {
        cmdSec = sec;
        cmdCount = 0;
    }
    // Safe boot allows status reads and STOP only. No configuration writes,
    // parser overrides or synthetic actions until a clean reboot.
    if (safeBoot && cmd != CMD_STATS && cmd != CMD_SELFTEST && cmd != CMD_TRIGGER_STOP) return;
    bool critical = (cmd == CMD_TRIGGER_STOP || cmd == CMD_PING);
    if (!critical) {
        if ((int32_t)(nowMs - cmdLockUntil) < 0) {
            cmdLocked++;
            lastHostMs = nowMs;
            return;
        }
        if (++cmdCount > CMD_FLOOD_PER_SEC) {
            cmdLockUntil = nowMs + CMD_FLOOD_LOCK_MS;
            cmdLocked++;
            stopTrigger();
            return;
        }
    }

    lastHostMs = nowMs;

    uint32_t now = micros();
    if (cmd == CMD_CLICK) {
        if (!directInputAllowed()) return;
        // ignore while a click is in flight or within cooldown
        if (clickPending || clickHolding || clickInCooldown(now))
            return;
        lastDrawnDelayMs = (uint16_t)randRange(clkDelayMin, clkDelayMax);
        clickAtUs = now + (uint32_t)lastDrawnDelayMs * 1000UL;
        clickDryRun = false;
        clickBoardControlled = false;
        clickPending = true;
        trgClicks++;                 // one counter for both click paths
    } else if (cmd == CMD_SET_TIMING) {
        setTimingFromPayload(body);
    } else if (cmd == CMD_DIAG) {
        // payload: [0..1] = capture window (ms), [2] bit0 = reset the learner
        uint16_t window = readBigEndian16(body);
        if (window < 200) window = 200;
        if (window > 30000) window = 30000;
        if (body[2] & 0x01) {
            Mou.resetLearner();
        }
        diagAtMs = millis() + window;
        diagPending = true;
    } else if (cmd == CMD_FRAME_POLICY) {
        // payload: [0] = pinned report length (0 = automatic)
        Mou.setPinnedLen(body[0]);
    } else if (cmd == CMD_TRIGGER_STATE) {
        // payload: [0] flags (bit0 = colour, bit1 = stop), [1..2] = TTL override
        uint8_t state = body[0];
        if (state & 0x02) {
            stopTrigger();
        } else {
            updateTriggerObservation((state & 0x01) != 0, readBigEndian16(body + 1));
        }
    } else if (cmd == CMD_SET_GATE) {
        // payload: [0] gate button bit index (0..31) or 0xFF
        //          [1] flags: bit0 arm, bit1 hold mode, bit2 dry run,
        //                     bit3 gate NOT required
        //          [2..3] hold interval ms, [4..5] jitter ms
        //          [6] max clicks per second (0 = unlimited)
        //          [7..8] colour TTL ms
        //          [9] pause chance, percent (0 = never skip a click)
        uint8_t bit = body[0];
        if (bit <= 31) gateBit = bit;
        uint8_t flags = body[1];
        trgHoldMode = (flags & 0x02) != 0;
        setTriggerDryRun((flags & 0x04) != 0);
        gateRequired = (flags & 0x08) == 0;
        uint16_t interval = readBigEndian16(body + 2);
        // A repeat rate faster than the full click lifecycle would be
        // silently dropped by requestClick(); clamp here so the knob cannot lie.
        const uint16_t minimumInterval = minClickIntervalMs();
        if (interval < minimumInterval) interval = minimumInterval;
        if (interval <= 60000) trgIntervalMs = interval;
        uint16_t jitter = readBigEndian16(body + 4);
        if (jitter <= 5000) trgJitterMs = jitter;
        trgMaxPerSec = body[6];
        rateLastMs = 0;
        uint16_t ttl = readBigEndian16(body + 7);
        if (ttl >= 50 && ttl <= 5000) trgTtlMs = ttl;
        uint8_t pause = len > 9 ? body[9] : 0;
        trgPausePct = (pause > 100) ? 100 : pause;
        // `param` carries the pinned mouse report length (0 = automatic). It was
        // authenticated but never read, so config.mouse_report_len was a knob
        // that did nothing unless CMD_FRAME_POLICY happened to be sent too.
        if (param < RPT_MAX_TRACKED_LEN) Mou.setPinnedLen(param);
        if (flags & 0x01) {
            // arm the board-side trigger only when explicitly asked
            trgEnabled = true;
        } else {
            stopTrigger();
        }
    } else if (cmd == CMD_TRIGGER_STOP) {
        stopTrigger();
    } else if (cmd == CMD_SAVE) {
        savePolicyToEeprom();
    } else if (cmd == CMD_LOAD) {
        loadPolicyFromEeprom();
    } else if (cmd == CMD_STATS) {
        sendStatsFrame();
    } else if (cmd == CMD_SELFTEST) {
        sendSelfTestFrame();
#ifdef PUPUE_BOARD_ID
    } else if (cmd == CMD_BOARD_REGISTER) {
        registerBoard(body);
#endif
    } else if (cmd == CMD_AIM_MOVE) {
        // payload: signed int16 LE dx, dy (4 bytes). Authentication, replay
        // protection and the command flood guard above already apply;
        // queueAimMove() clamps each axis and joins the pending/flush path.
        queueAimMove((int16_t)readLe16(body), (int16_t)readLe16(body + 2));
    } else if (cmd == CMD_NOISE) {
        // accepted (authenticated), then deliberately ignored: it keeps the
        // RawHID bus looking busy without affecting the trigger. Passthrough is
        // a separate path and is never touched here.
    }
}

static void clickTick() {
    uint32_t nowMs = millis();
    uint32_t now = micros();
    clickInCooldown(now);
    if (clickBoardControlled && !boardInputAllowed(nowMs)) {
        cancelClick();
        return;
    }
    if (!clickBoardControlled && (clickPending || clickHolding) && !directInputAllowed()) {
        cancelClick();
        return;
    }
    if (clickPending && (int32_t)(now - clickAtUs) >= 0) {
        clickPending = false;
        if (!clickDryRun) {
            botPress();
            clickHolding = true;
            lastDrawnHoldMs = (uint16_t)randRange(clkHoldMin, clkHoldMax);
            clickAtUs = now + (uint32_t)lastDrawnHoldMs * 1000UL;
        } else {
            // dry run: the whole state machine runs, the mouse never moves
            lastDrawnHoldMs = (uint16_t)randRange(clkHoldMin, clkHoldMax);
            clickAtUs = now + (uint32_t)lastDrawnHoldMs * 1000UL;
            clickHolding = true;
        }
        if (clickCount < 0xFFFF) clickCount++;
    } else if (clickHolding && (int32_t)(now - clickAtUs) >= 0) {
        if (!clickDryRun) botRelease();
        clickHolding = false;
        clickDryRun = false;
        clickBoardControlled = false;
        startClickCooldown(now);
    }
}

// Fail-safe: never leave the bot's left button down if the host stopped talking
// (cable pulled, PC asleep, client killed mid-click).
static void failSafeTick() {
    if (!trgEnabled && !clickPending && !clickHolding && !botLmb) return;
    if ((uint32_t)(millis() - lastHostMs) <= HOST_TIMEOUT_MS) return;
    if (hostTimeouts != UINT8_MAX) ++hostTimeouts;
    stopTrigger();
}

void setup() {
    // A watchdog reset leaves WDRF latched in MCUSR. On AVR the watchdog stays
    // enabled after such a reset, so without this the board can reset again
    // inside setup() and boot-loop: the mouse simply disappears from the bus.
    // Caterina may already have cleared the register. A zero value is unknown.
    bootResetFlags = MCUSR & 0x1F;
    MCUSR &= ~_BV(WDRF);
#ifdef ENABLE_WDT
    wdt_disable();
    wdt_enable(WDTO_8S);
#endif
    beginBootHealth();

    Mouse.begin();
    RawHID.begin(rawhidData, sizeof(rawhidData));
    rawHidReady = true;

    // USB Host Shield: real mouse pass-through
    usbHostReady = (Usb.Init() != -1);
    if (!usbHostReady) logFault(INIT_FAILED);
    Hid.SetReportParser(0, &Mou);

    // Seed RNG from noise
    uint32_t seed = (uint32_t)analogRead(A0) << 16;
    seed |= analogRead(A1);
    seed ^= micros();
    rngState = seed ? seed : 0xDEADBEEF;

    // start from a known state: no buttons held by anybody
    physButtons = 0;
    physButtonsMs = 0;
    botLmb = false;
    Mouse.releaseAll();

    // restore the persisted policy/timing (EEPROM). The board then behaves the
    // same after a power cycle even if the PC never connects.
    if (!safeBoot) loadPolicyFromEeprom();
#ifdef PUPUE_BOARD_ID
    readBoardId();
#endif
    // the board-side trigger is never armed at boot: an explicit command is
    // required, so a stray reset can not start clicking on its own.
    trgEnabled = false;
    trgColor = false;
    trgWasPresent = false;

    lastMoveFlush = millis();
    lastHostMs = millis();

}

static void pumpHostShield() {
    if (usbHostReady) Usb.Task();
    checkMouseConnection();
    const uint8_t state = Usb.getUsbTaskState();
    // Normal detach, an idle mouse and an absent PC application are healthy.
    // Time only failed initialization or a stuck enumeration.
    if (usbHostReady && ((state == USB_STATE_RUNNING && mouseConnected()) ||
        state < USB_DETACHED_SUBSTATE_ILLEGAL)) {
        hostRecovering = false;
        return;
    }
    if (!hostRecovering) {
        hostRecovering = true;
        hostFaultStart = millis();
        return;
    }
    if ((uint32_t)(millis() - hostFaultStart) < 5000UL) return;
    if (usbHostReady) logFault(HOST_ERROR);
    stopTrigger();
    if (usbHostReady) Hid.Release();
    countEvent(hostRetries);
    usbHostReady = Usb.Init() != -1;
    Usb.setUsbTaskState(USB_DETACHED_SUBSTATE_INITIALIZE);
    logFault(usbHostReady ? HOST_RESTARTED : INIT_FAILED);
    hostFaultStart = millis();
}

// A power-on gesture only. Replugging the mouse or wrapping millis() cannot
// reopen this window. Never write the policy or generate a button edge here.
static void checkStartupButtons() {
    if (startupEnded) return;
    const uint32_t now = millis();
    if (now >= 8000) startupEnded = true;
    else if (mouseWasConnected && physButtons == (HS_BTN_PREV | HS_BTN_NEXT) &&
             now - lastEdgeMs[3] >= 2000 && now - lastEdgeMs[4] >= 2000) {
        startupEnded = mouseOnly = safeBoot = true;
        stopTrigger();
    }
}

void loop() {
#ifdef ENABLE_WDT
    wdt_reset();
#endif

    // Pump the USB Host Shield — real mouse events are forwarded to the PC
    if (bootGuard && millis() >= 20000UL) bootGuard = 0;
    if (USBDevice.isSuspended()) {
        // Consume downstream traffic without sending motion to a sleeping PC.
        Mou.sleeping = true;
        if (usbHostReady) Usb.Task();
        return;
    }
    if (Mou.sleeping) {
        Mou.sleeping = false;
        if (wakeCount != UINT8_MAX) ++wakeCount;
        resetMouseState();
        lastMoveFlush = millis();
        diagPending = false;
        while (RawHID.available() > 0) (void)RawHID.read();
    }
    pumpHostShield();
    checkStartupButtons();
    failSafeTick();

    int rxAvail = RawHID.available();
    if (rxAvail >= (int)sizeof(rawhidData)) {
        // Snapshot the report BEFORE draining: rawhidData is also the landing
        // buffer for the next OUT transfer, so a report that arrives during
        // processPacket (or right after the drain) would overwrite the packet we
        // are about to authenticate. That race silently ate every second
        // command: setup() accepted both reports, only one reached dispatch.
        uint8_t pkt[sizeof(rawhidData)];
        memcpy(pkt, rawhidData, sizeof(pkt));
        for (size_t i = 0; i < sizeof(rawhidData); i++) {
            (void)RawHID.read();
        }
        processPacket(pkt);
        // Some Windows stacks include the report ID in the control transfer, so
        // a report can be one byte longer than the buffer. Drain the tail too:
        // a non-zero dataAvailable makes RawHID_::setup() reject every
        // following report, which looks like "every second command is lost".
        int tail = RawHID.available();
        if (tail > 0 && tail < (int)sizeof(rawhidData)) {
            while (RawHID.available() > 0) {
                (void)RawHID.read();
            }
        }
    } else if (rxAvail > 0) {
        // Stale partial report (or a tail left by the previous one): drop it
        // instead of letting it block the next full report forever.
        while (RawHID.available() > 0) {
            (void)RawHID.read();
        }
    }

    // Apply incoming stop before flushing queued host movement or presses.
    if ((int32_t)(millis() - lastMoveFlush) >= (int32_t)PASS_THROTTLE_MS) {
        flushMoves();
        lastMoveFlush = millis();
    }
    clickTick();
    triggerTick();
    diagTick();
}

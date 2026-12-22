#include "hidmouserptparser.h"
#include <Arduino.h>
#include <string.h>

void MouseDescriptor::Parse(uint16_t size, const uint8_t *data, const uint16_t &offset) {
    // Whitelist canonical Mouse/Pointer collections with one button byte,
    // relative signed X,Y and an optional Wheel, all on the same report.
    // Never trust a partial prefix of a vendor or composite descriptor.
    length = reportId = 0;
    buttonMask = 0xFF;
    static const uint8_t mouse[] = {5, 1, 9, 2, 0xA1, 1};
    static const uint8_t pointer[] = {9, 1, 0xA1, 0};
    static const uint8_t buttons[] = {5, 9, 0x19, 1, 0x29};
    static const uint8_t bits[] = {0x15, 0, 0x25, 1, 0x95};
    static const uint8_t bitfield[] = {0x75, 1, 0x81, 2};
    static const uint8_t axes[] = {5, 1, 9, 0x30, 9, 0x31};
    static const uint8_t range[] = {0x15, 0x81, 0x25, 0x7F, 0x75, 8, 0x95};
    static const uint8_t relative[] = {0x81, 6, 0xC0, 0xC0};
    if (offset || !data || size < 39 || size > 54 || memcmp(data, mouse, sizeof(mouse))) return;
    const uint8_t *p = data + sizeof(mouse);
    uint8_t id = 0;
    if (*p == 0x85) {
        id = p[1];
        if (!id) return;
        p += 2;
    }
    const bool nested = !memcmp(p, pointer, sizeof(pointer));
    if (nested) {
        p += sizeof(pointer);
        if (!id && *p == 0x85) {
            id = p[1];
            if (!id) return;
            p += 2;
        }
    }
    const uint8_t count = p[5];
    if (memcmp(p, buttons, sizeof(buttons)) || count < 3 || count > 8 ||
        memcmp(p + 6, bits, sizeof(bits)) || p[11] != count ||
        memcmp(p + 12, bitfield, sizeof(bitfield))) return;
    p += 16;
    if (count < 8) {
        if (p[0] != 0x95 || p[1] != 1 || p[2] != 0x75 || p[3] != 8 - count ||
            p[4] != 0x81 || (p[5] != 1 && p[5] != 3)) return;
        p += 6;
    }
    // The longest prefix above is 34 bytes. Validate the entire remainder
    // before comparing the axis declarations, wheel and end collections.
    const uint8_t remaining = size - (p - data) - nested;
    if ((remaining != 17 && remaining != 19) || memcmp(p, axes, sizeof(axes))) return;
    p += sizeof(axes);
    if (remaining == 19) {
        if (p[0] != 9 || p[1] != 0x38) return;
        p += 2;
    }
    if (memcmp(p, range, sizeof(range)) || p[7] != (remaining == 19 ? 3 : 2) ||
        memcmp(p + 8, relative, 3 + nested)) return;
    length = p[7] + 1;
    reportId = id;
    buttonMask = (1u << count) - 1;
}

void HIDMouseReportParser::startBootstrap() { learnerStartMs = millis(); }

// Buttons: bits 1..32 (M1=1, M2=2, M3=4, M4=8/XButton1, M5=16/XButton2, ...)
#define MOUSE_BUTTONS_MAX 32

HIDMouseReportParser::HIDMouseReportParser(void *) : previousButtonsState(0), forwardedLength(0)
{
    resetLearner();
}

void HIDMouseReportParser::resetLearner(bool disconnected)
{
    for (uint8_t i = 0; i < RPT_MAX_TRACKED_LEN; i++) {
        lenVotes[i] = 0;
        lenLastSeen[i] = 0;
        for (uint8_t b = 0; b < RPT_SAMPLE_BYTES; b++) {
            lenFirst[i][b] = 0;
            lenLast[i][b] = 0;
        }
    }
    if (!disconnected) {
        totalReports = 0;
        droppedReports = 0;
        malformedReports = 0;
        pinnedLen = 0;
    }
    if (disconnected) previousButtonsState = forwardedLength = 0;
    // A disconnect clears every learned bit but keeps an explicit pin (and the
    // trust that belongs to it). Without a pin, auto starts from scratch.
    learnedMask = 0;
    trustedMask = pinnedLen ? (uint16_t)(1u << pinnedLen) : 0;
    lastLen = 0;
    lastFlags = 0;
    learnerStartMs = millis();
}

void HIDMouseReportParser::setPinnedLen(uint8_t len)
{
    if (!validPolicy(len)) return; // a bad request cannot silently remove a pin
    if (len == pinnedLen) return;
    if (pinnedLen) {
        // Leaving a pin must not leave its trust behind. A bit that was added
        // only by the pin is removed; if the learner independently qualified
        // this length (two frames within RPT_TRUST_GAP_MS), its evidence stays.
        // Its votes are cleared in every case so the old pinned length cannot
        // keep winning the "busiest trusted length" selection without a fresh
        // stream. With no pin it must be re-learned before auto trusts it.
        const uint16_t oldBit = (uint16_t)(1u << pinnedLen);
        if (!(learnedMask & oldBit)) trustedMask &= (uint16_t)~oldBit;
        lenVotes[pinnedLen] = 0;
        lenLastSeen[pinnedLen] = 0;
    }
    pinnedLen = len;
    if (pinnedLen) {
        // a pinned length is trusted at once, no learning needed
        trustedMask |= (uint16_t)(1u << pinnedLen);
    } else {
        // Automatic mode: only lengths with independent learner evidence are
        // trusted. This drops any remaining bits that came from a pin.
        trustedMask &= learnedMask;
    }
}

// The manual policy has priority over the descriptor and the learner.
uint8_t HIDMouseReportParser::activeLength()
{
    if (pinnedLen) return pinnedLen;
    if (layoutLength) return layoutLength;
    return trustedLength();
}

uint8_t HIDMouseReportParser::trustedLength()
{
    uint8_t best = 0;
    uint16_t bestVotes = 0;
    for (uint8_t i = 0; i < RPT_MAX_TRACKED_LEN; i++) {
        if (!((trustedMask >> i) & 1)) continue;
        if (lenVotes[i] > bestVotes) {
            bestVotes = lenVotes[i];
            best = i;
        }
    }
    return best;
}

// Count the frame, learn whether its length is a live pointer stream, and
// decide whether it may be forwarded. See the header for the rationale.
bool HIDMouseReportParser::shouldForward(uint8_t len, uint32_t now)
{
    lastFlags = 0;
    // Parse has validated len. Vote count, unlike a millis() sentinel, works
    // even when a report lands exactly at timer wrap.
    if (lenVotes[len] != 0 && (now - lenLastSeen[len]) <= RPT_TRUST_GAP_MS) {
        learnedMask |= (uint16_t)(1u << len);
        trustedMask |= (uint16_t)(1u << len);
    }
    if (lenVotes[len] != UINT16_MAX) lenVotes[len]++;
    lenLastSeen[len] = now;

    uint8_t best = activeLength();
    if (best != 0) {
        if (len == best) {
            lastFlags = 0x01;
            return true;
        }
        lastFlags = 0x02;                       // a different (status) frame
        return false;
    }

    // Nothing trustworthy yet: forward briefly so an unusual mouse still works
    // from its very first frames.
    if ((now - learnerStartMs) < RPT_BOOTSTRAP_MS) {
        lastFlags = 0x01;
        return true;
    }

    // Only slow/lonely frames have been seen: there is no pointer stream here,
    // so forward nothing (this is the "mouse is charging, only status frames
    // arrive" case that used to move the cursor by itself).
    lastFlags = 0x02 | 0x04;
    return false;
}

void HIDMouseReportParser::Parse(USBHID *hid, bool is_rpt_id, uint8_t len, uint8_t *buf)
{
    (void)hid;
    if (sleeping) return;
    totalReports++;
    // HIDComposite passes the entire packet, including the report ID when
    // present. Never infer an ID from the first button byte.
    if ((is_rpt_id || layoutId) && buf && len) {
        if (layoutId && *buf != layoutId) {
            lastFlags = 0x02;
            droppedReports++;
            countEvent(otherDrops);
            return;
        }
        ++buf;
        --len;
    }
    if (!buf || len < 3 || len >= RPT_MAX_TRACKED_LEN) {
        lastFlags = 0x02;
        droppedReports++;
        countEvent(malformedReports);
        return;
    }
    lastLen = len;

#if DEBUG_SERIAL
    if (debugRaw) {
        Serial.print(F("RAW len="));
        Serial.print(len);
        Serial.print(F(" bytes:"));
        for (uint8_t i = 0; i < len; i++) {
            Serial.print(' ');
            if (buf[i] < 16) Serial.print('0');
            Serial.print(buf[i], HEX);
        }
        Serial.println();
    }
#endif

    uint32_t now = millis();
    // keep samples before the decision (the DIAG dump shows even dropped frames)
    for (uint8_t i = 0; i < RPT_SAMPLE_BYTES && i < len; i++) {
        if (lenVotes[len] == 0) lenFirst[len][i] = buf[i];
        lenLast[len][i] = buf[i];
    }

    if (!shouldForward(len, now)) {
        droppedReports++;
        if (pinnedLen) countEvent(pinnedDrops);
        else if (lastFlags & 4) countEvent(learningDrops);
        else countEvent(otherDrops);
        // A first button press can outlive bootstrap before the stream is
        // trusted. Only release previously forwarded bits from the same
        // layout. Never forward a new press, movement or wheel from here.
        if (len == forwardedLength && (previousButtonsState & ~buf[0])) {
            previousButtonsState &= buf[0];
            onButtonMask(previousButtonsState);
        }
        return;
    }

    // Типовая раскладка игровой мыши (ATTACK SHARK R5 ULTRA и аналоги):
    //   buf[0]     — кнопки (битовая маска: 1=L, 2=R, 4=M, 8=M4, 16=M5)
    //   buf[1]     — wheel (int8)
    //   buf[2..3]  — X (int16 LE)
    //   buf[4..5]  — Y (int16 LE)
    // Boot-мыши (4 байта): [btn, x, y, wheel].

    uint16_t buttonsState = buf[0] & layoutMask;
    int16_t xMovement = 0;
    int16_t yMovement = 0;
    int8_t scrollValue = 0;

    if (len >= 6) {
        // Игровой формат: кнопки + wheel + 16-бит X/Y
        scrollValue = (int8_t)buf[1];
        xMovement = (int16_t)(((uint16_t)buf[3] << 8) | buf[2]);
        yMovement = (int16_t)(((uint16_t)buf[5] << 8) | buf[4]);
    } else {
        // Boot relative X/Y, optionally followed by wheel and a padding byte.
        xMovement = (int8_t)buf[1];
        yMovement = (int8_t)buf[2];
        if (len >= 4) scrollValue = (int8_t)buf[3];
    }

    // Hand the whole mask to main.cpp, which merges it with the bot's left
    // button (arbitration) and pushes the result to the PC. This is what keeps
    // a bot click from releasing a button the user is physically holding.
    onButtonMask(buttonsState);

    // Per-button edges are still reported for sketches that want them.
    for (uint16_t buttonId = 1; buttonId <= MOUSE_BUTTONS_MAX; buttonId <<= 1)
    {
        if (buttonsState & buttonId)
        {
            if (!(previousButtonsState & buttonId))
            {
                onButtonDown(buttonId);
            }
        }
        else
        {
            if (previousButtonsState & buttonId)
            {
                onButtonUp(buttonId);
            }
        }
    }
    previousButtonsState = (uint8_t)buttonsState;
    forwardedLength = len;

    if (xMovement != 0 || yMovement != 0)
    {
        onMouseMove(xMovement, yMovement);
    }
    if (scrollValue != 0)
    {
        onScroll(scrollValue);
    }
}

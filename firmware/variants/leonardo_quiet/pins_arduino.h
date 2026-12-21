#ifndef PUPUE_LEONARDO_QUIET_VARIANT_H
#define PUPUE_LEONARDO_QUIET_VARIANT_H

#include <leonardo/pins_arduino.h>

#undef TX_RX_LED_INIT
#undef TXLED0
#undef TXLED1
#undef RXLED0
#undef RXLED1

// Leonardo's RX indicator shares PB0 with the AVR hardware SS pin. Leave it
// high as an output for SPI master mode, and stop USB from pulsing it low.
#define TX_RX_LED_INIT do { \
    PORTD |= _BV(PD5); PORTB |= _BV(PB0); PORTC &= ~_BV(PC7); \
    DDRD |= _BV(PD5); DDRB |= _BV(PB0); DDRC |= _BV(PC7); \
} while (0)
#define TXLED0 ((void)0)
#define TXLED1 ((void)0)
#define RXLED0 ((void)0)
#define RXLED1 ((void)0)

#endif

/* The hardware layer. src/board.rs and src/radio.rs declare the same functions
 * in Rust. All of them are for the main loop, except the interrupt handlers and
 * where it says otherwise. */
#ifndef BOARD_H
#define BOARD_H

#include <stdbool.h>
#include <stdint.h>

/* build.rs defines PACKET, the size of the largest request or response. */

/* The same numbers as Button in core/src/platform.rs. */
enum board_button {
	BUTTON_NONE = -1,
	BUTTON_TOP,
	BUTTON_TOP_LONG,
	BUTTON_SIDE,
	BUTTON_SIDE_LONG,
	BUTTON_OFF,
};

void board_init(void);
/* For work that may take longer than the watchdog allows. */
void board_feed_watchdog(void);
void board_watchdog(bool enabled);
/* CPU cycles since the start, 60 million a second. */
uint64_t board_cycles(void);
uint32_t board_millis(void);
/* The MAC address that WCH gave the chip. */
void board_unique(uint8_t unique[6]);
/* The enum board_button that was pressed since the last call. */
int32_t board_button(void);
/* Does not return. A button or USB power resets the chip. */
void board_power_off(void);
/* Copies an Overlay of core/src/platform.rs into the RAM, unless it is there. */
void board_load(uint8_t overlay);
void GPIOA_IRQHandler(void);

/* None of these report errors. Whoever writes has to read it back, as Upload::commit
 * in core/src/storage.rs does. */
void flash_erase(uint32_t address);
void flash_write(uint32_t address, const uint8_t *data, uint32_t len);
/* Replaces a page of the data flash, which is separate and has its own addresses. */
void flash_save_data(uint32_t address, const void *data, uint32_t len);
/* Copies a firmware image over the running one and restarts. */
void flash_install(uint32_t from, uint32_t len);

void leds_pause(void);
void leds_resume(void);

void clock_init(void);
/* Local time in milliseconds since 2020. Returns false if it was never set. */
bool clock_get(uint64_t *millis);
void clock_set(uint64_t millis);
void clock_poll(void);
void clock_power_off(void);

/* Leaves the bus. */
void usb_off(void);

/* For good: the interrupt stays masked. */
void radio_switch_off(void);
/* Waits until the radio has nothing to do for this long, but not forever. */
void radio_wait_for_pause(uint32_t millis);

#endif

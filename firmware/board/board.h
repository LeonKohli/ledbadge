/* The hardware layer. src/board.rs and src/radio.rs declare the same functions
 * in Rust. All of them are for the main loop, except the interrupt handlers and
 * where it says otherwise. */
#ifndef BOARD_H
#define BOARD_H

#include <stdbool.h>
#include <stdint.h>

/* build.rs defines these from the constants in Rust:
 * LED_COLS and LED_ROWS, the size of the display.
 * PACKET, the size of the USB endpoints, and of the largest request or response.
 * RADIO_MAX_PAYLOAD, the most that radio_start_sending and radio_reply take. */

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
/* Feeds the watchdog and sleeps for a millisecond or until board_wake. Without this
 * call the watchdog resets the badge after half a second. */
void board_poll(void);
/* For an interrupt that has something for the main loop. */
void board_wake(void);
/* For work that may take longer than the watchdog allows. */
void board_feed_watchdog(void);
void board_watchdog(bool enabled);
/* CPU cycles since the start, 60 million a second. */
uint64_t board_cycles(void);
uint32_t board_millis(void);
/* Not for cryptography, see crypto_random. */
uint32_t board_random(void);
/* The MAC address that WCH gave the chip. */
void board_unique(uint8_t unique[6]);
uint16_t board_battery_mv(void);
bool board_charging(void);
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

/* AES-128. This and crypto_random are for the radio interrupt, or for the main loop
 * after radio_lock: there is only one AES unit. */
void crypto_encrypt(const uint32_t key[4], const uint32_t block[4], uint32_t encrypted[4]);
void crypto_random(uint32_t random[4]);
/* Needs the ADC, so it comes before the first board_battery_mv. */
void crypto_init(void);

void leds_init(void);
void TMR0_IRQHandler(void);
/* Takes one level per LED, column by column. Levels from 0 to 255 are
 * perceptually even steps and are scaled down so that 255 becomes max. Drops
 * the frame if the previous one has not been shown yet. */
void leds_show(const uint8_t levels[LED_COLS][LED_ROWS], uint8_t max);
void leds_pause(void);
void leds_resume(void);

void clock_init(void);
/* Local time in milliseconds since 2020. Returns false if it was never set. */
bool clock_get(uint64_t *millis);
void clock_set(uint64_t millis);
void clock_poll(void);
void clock_power_off(void);

void usb_init(void);
/* Leaves the bus. */
void usb_off(void);
/* Saves power: switches USB off while no computer is connected, and on again. */
void usb_poll(void);
void USB_IRQHandler(void);
/* The next piece of the byte stream. Returns its length, 0 if there is none. */
uint8_t usb_receive(uint8_t data[PACKET]);
/* Whether the host has yet to fetch the last response. Until then, usb_send must
 * not be called. */
bool usb_sending(void);
/* len must be less than PACKET, because only a short packet ends a transfer. */
void usb_send(const uint8_t *data, uint8_t len);

/* The Radio trait of ble/src/radio.rs, which explains these functions and the
 * unit of all times. The radio interrupt calls them, too. The main loop has to
 * mask it first, with radio_lock. */
uint32_t radio_now(void);
void radio_set_alarm(uint32_t at);
void radio_start_sending(uint8_t channel, uint32_t access_address, uint32_t crc_init, uint8_t header,
			 const uint8_t *payload, uint8_t len);
void radio_start_listening(uint8_t channel, uint32_t access_address, uint32_t crc_init);
void radio_reply(uint8_t header, const uint8_t *payload, uint8_t len);
void radio_keep_listening(void);
void radio_stop(void);
void radio_off(void);

void radio_init(void);
void radio_lock(void);
void radio_unlock(void);
void LLE_IRQHandler(void);
/* Whether a packet is being sent or received. The LEDs must not switch then: the
 * noise would damage it. For the LED interrupt. */
bool radio_is_busy(void);
/* Waits until the radio has nothing to do for this long, but not forever. */
void radio_wait_for_pause(uint32_t millis);

/* Defined in src/radio.rs and called from the radio interrupt. len is 0 if the
 * packet had a wrong CRC. */
void ble_sent(uint32_t at);
void ble_received(uint32_t at, const uint8_t *pdu, uint32_t len, int8_t rssi);
void ble_alarm_fired(void);

#endif

/* Writes the flash: stored objects, the page of the clock, and new firmware. */
#include "CH58x_common.h"
#include "board.h"

/* The longest time to write one packet, in milliseconds. An erase takes 17, which is
 * longer than most pauses of the radio: Bluetooth packets are lost, and sent again. */
#define FLASH_WRITE_TIME 5

/* While flash is erased or written, no code can run from it. The vendor's routine
 * behind the FLASH_ and EEPROM_ macros therefore runs from RAM and masks all
 * interrupts itself. The LEDs have to be dark by then, as nothing switches them.
 * Interrupts are masked here already, so that the radio does not use the pause. */
static uint32_t begin(void)
{
	uint32_t enabled;

	radio_wait_for_pause(FLASH_WRITE_TIME);
	leds_pause();
	SYS_DisableAllIrq(&enabled);
	return enabled;
}

static void finish(uint32_t enabled)
{
	SYS_RecoverIrq(enabled);
	leds_resume();
	board_feed_watchdog();
}

void flash_erase(uint32_t address)
{
	uint32_t enabled = begin();

	FLASH_ROM_ERASE(address, EEPROM_BLOCK_SIZE);
	finish(enabled);
}

void flash_write(uint32_t address, const uint8_t *data, uint32_t len)
{
	uint32_t words[PACKET / 4];

	while (len) {
		uint32_t part = len < sizeof(words) ? len : sizeof(words);
		uint32_t enabled;

		memset(words, 0xFF, sizeof(words));
		memcpy(words, data, part);
		enabled = begin();
		FLASH_ROM_WRITE(address, words, (part + 3) & ~3u);
		finish(enabled);
		address += part;
		data += part;
		len -= part;
	}
}

void flash_save_data(uint32_t address, const void *data, uint32_t len)
{
	uint32_t enabled = begin();

	EEPROM_ERASE(address, EEPROM_PAGE_SIZE);
	EEPROM_WRITE(address, (void *)(uintptr_t)data, len);
	finish(enabled);
}

/* Runs from RAM, because it overwrites the code in flash, and never returns to it. */
__HIGH_CODE
__attribute__((noreturn, noinline))
static void replace_firmware(uint32_t from, uint32_t len)
{
	uint32_t buffer[EEPROM_PAGE_SIZE / 4];
	uint32_t end = (len + EEPROM_PAGE_SIZE - 1) & ~(EEPROM_PAGE_SIZE - 1u);
	uint32_t lowest = UINT32_MAX;

	/* The start comes last. If the power fails before that, the chip has no half
	 * firmware to run, and its boot loader can wait for a new one. */
	FLASH_ROM_ERASE(0, EEPROM_BLOCK_SIZE);
	for (uint32_t at = end; at;) {
		/* If a page never takes its content, the watchdog ends the attempts, so that
		 * the boot loader can be reached. */
		if (at < lowest) {
			lowest = at;
			R8_WDOG_COUNT = 0;
		}
		if (at == end || at % EEPROM_BLOCK_SIZE == 0)
			FLASH_ROM_ERASE((at - 1) & ~(EEPROM_BLOCK_SIZE - 1u), EEPROM_BLOCK_SIZE);
		at -= EEPROM_PAGE_SIZE;
		for (unsigned i = 0; i < EEPROM_PAGE_SIZE / 4; i++)
			buffer[i] = ((volatile uint32_t *)(from + at))[i];
		FLASH_ROM_WRITE(at, buffer, EEPROM_PAGE_SIZE);
		for (unsigned i = 0; i < EEPROM_PAGE_SIZE / 4; i++) {
			// cppcheck-suppress nullPointer ; flash starts at address 0
			if (((volatile uint32_t *)at)[i] != buffer[i]) {
				/* Start this block again. */
				at = (at | (EEPROM_BLOCK_SIZE - 1u)) + 1;
				if (at > end)
					at = end;
				break;
			}
		}
	}
	FLASH_ROM_SW_RESET();
	sys_safe_access_enable();
	R8_RST_WDOG_CTRL |= RB_SOFTWARE_RESET;
	sys_safe_access_disable();
	while (1)
		;
}

void flash_install(uint32_t from, uint32_t len)
{
	uint32_t enabled;

	leds_pause();
	SYS_DisableAllIrq(&enabled);
	usb_off();	/* so that the host notices the restart */
	replace_firmware(from, len);
}

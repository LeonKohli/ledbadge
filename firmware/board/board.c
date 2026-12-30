/* Start-up, watchdog, buttons, battery, power and flash. */
#include "CH58x_common.h"
#include "board.h"

#define PIN_TOP GPIO_Pin_1		/* port A, high or low when pressed, see sense_top */
#define PIN_SIDE GPIO_Pin_22		/* port B, low when pressed */
#define PIN_CHARGING GPIO_Pin_0		/* port A, low while charging */
#define PIN_BATTERY GPIO_Pin_5		/* port A, behind a voltage divider */

#define BATTERY_ADC_CHANNEL 1
#define BATTERY_SAMPLES 16
#define ADC_STEPS 4096
#define ADC_RANGE_MV 2100
/* In kiloohms, from the battery to the pin and from there to ground. */
#define DIVIDER_HIGH 182
#define DIVIDER_LOW 100

/* All in milliseconds. */
#define DEBOUNCE 20
#define PULL_SETTLE 10
#define LONG_PRESS 500
#define OFF_PRESS 3000		/* long, because a jacket can press the button */
#define BOOT_LOADER_PRESS 10000

/* ---- time and watchdog */

void board_feed_watchdog(void)
{
	R8_WDOG_COUNT = 0;
}

void board_watchdog(bool enabled)
{
	board_feed_watchdog();
	WWDG_ResetCfg(enabled ? ENABLE : DISABLE);
}

__attribute__((noreturn))
static void reset_by_watchdog(void)
{
	while (1)
		;
}

uint64_t board_cycles(void)
{
	const volatile uint32_t *count = (const volatile uint32_t *)&SysTick->CNT;
	uint32_t high, low;

	do {
		high = count[1];
		low = count[0];
	} while (high != count[1]);
	return (uint64_t)high << 32 | low;
}

uint32_t board_millis(void)
{
	return (uint32_t)(board_cycles() / (FREQ_SYS / 1000));
}

/* ---- random numbers and unique address */

static uint32_t random_state;

static void stir(uint32_t value)
{
	random_state = (random_state ^ value) * 0x9E3779B1u;
	random_state ^= random_state >> 15;
}

uint32_t board_random(void)
{
	stir((uint32_t)board_cycles());
	return random_state;
}

void board_unique(uint8_t unique[6])
{
	uint32_t words[2];	/* because the library writes whole words */

	GetMACAddress(words);
	memcpy(unique, words, 6);
}

/* ---- battery */

static int16_t adc_offset;

static void battery_init(void)
{
	GPIOA_ModeCfg(PIN_BATTERY, GPIO_ModeIN_Floating);
	GPIOA_ModeCfg(PIN_CHARGING, GPIO_ModeIN_PU);
	ADC_ExtSingleChSampInit(SampleFreq_3_2, ADC_PGA_0);
	adc_offset = ADC_DataCalib_Rough();
	ADC_ChannelCfg(BATTERY_ADC_CHANNEL);
}

/* The ADC only gets power while it is needed. Its noise seeds board_random. */
uint16_t board_battery_mv(void)
{
	int32_t sum = 0;

	R8_ADC_CFG |= RB_ADC_POWER_ON;
	DelayUs(100);	/* until it has settled */
	for (int i = 0; i < BATTERY_SAMPLES; i++) {
		uint16_t value = ADC_ExcutSingleConver();

		stir(value);
		sum += value + adc_offset;
	}
	R8_ADC_CFG &= ~RB_ADC_POWER_ON;
	if (sum < 0)
		sum = 0;
	return (uint16_t)((uint64_t)sum * ADC_RANGE_MV * (DIVIDER_HIGH + DIVIDER_LOW) / DIVIDER_LOW /
			  ADC_STEPS / BATTERY_SAMPLES);
}

bool board_charging(void)
{
	return !GPIOA_ReadPortPin(PIN_CHARGING);
}

/* ---- buttons */

enum { TOP, SIDE };

static struct button {
	bool down;
	bool used;		/* this press was reported already, or is to be ignored */
	uint32_t changed_at;
} buttons[2];

static struct {
	bool down;
	bool pulled_up;
	bool high_when_pulled_down;
	bool open;		/* connected to nothing, by the last two samples */
	bool floats;		/* was open twice in a row */
	bool low_seen;		/* since it was last high */
	uint8_t sensed;		/* how often, up to 2 */
	uint32_t pulled_at;
} top_pin;

static void pull_top(bool up)
{
	uint32_t enabled;

	/* The LED interrupt changes other bits of the same registers. */
	SYS_DisableAllIrq(&enabled);
	GPIOA_ModeCfg(PIN_TOP, up ? GPIO_ModeIN_PU : GPIO_ModeIN_PD);
	SYS_RecoverIrq(enabled);
	top_pin.pulled_up = up;
	top_pin.pulled_at = board_millis();
}

/* The top button connects its pin to the supply on some boards and to ground on
 * others. A released one leaves it open, so that it follows the pull resistor.
 * Therefore the pin is pulled down and up in turn, and is pressed if it stays the
 * same. Low only counts once the pin was seen open, in case a board has a pull-down
 * resistor of its own. */
static void sense_top(void)
{
	bool high, was_pulled_up = top_pin.pulled_up;

	if (board_millis() - top_pin.pulled_at < PULL_SETTLE)
		return;
	high = !!GPIOA_ReadPortPin(PIN_TOP);
	if (!was_pulled_up) {
		top_pin.high_when_pulled_down = high;
	} else if (high && top_pin.high_when_pulled_down) {
		top_pin.down = true;
		top_pin.low_seen = false;
	} else if (high) {
		/* Once is not enough: a press between two samples looks the same. */
		top_pin.floats |= top_pin.open;
		top_pin.down = false;
	} else if (!top_pin.high_when_pulled_down) {
		top_pin.down = top_pin.floats;
		top_pin.low_seen = true;
	}
	if (was_pulled_up)
		top_pin.open = high && !top_pin.high_when_pulled_down;
	if (top_pin.sensed < 2)
		top_pin.sensed++;
	pull_top(!was_pulled_up);
}

static bool sensed_both_ways(void)
{
	return top_pin.sensed >= 2;
}

static bool top_is_active_low(void)
{
	return top_pin.floats && top_pin.low_seen;
}

static bool is_down(int number)
{
	return number == TOP ? top_pin.down : !GPIOB_ReadPortPin(PIN_SIDE);
}

static void buttons_init(void)
{
	GPIOB_ModeCfg(PIN_SIDE, GPIO_ModeIN_PU);
	pull_top(false);
	/* Once in each direction, before the first press counts. */
	while (!sensed_both_ways())
		sense_top();
	/* The press that switched the badge on does nothing else. */
	buttons[TOP].down = is_down(TOP);
	buttons[SIDE].down = is_down(SIDE);
	buttons[TOP].used = is_down(TOP);
	buttons[SIDE].used = is_down(SIDE);
}

static int32_t scan_button(int number, int32_t short_press, int32_t long_press, uint32_t now)
{
	struct button *button = &buttons[number];
	uint32_t age = now - button->changed_at;

	if (is_down(number) != button->down && age > DEBOUNCE) {
		button->down = !button->down;
		button->changed_at = now;
		if (!button->down) {
			bool is_short = !button->used;

			button->used = false;
			return is_short ? short_press : BUTTON_NONE;
		}
	} else if (button->down && !button->used && age > LONG_PRESS) {
		button->used = true;
		return long_press;
	}
	return BUTTON_NONE;
}

int32_t board_button(void)
{
	uint32_t now = board_millis();
	int32_t top, side;

	sense_top();
	if (buttons[TOP].down && now - buttons[TOP].changed_at > OFF_PRESS)
		return BUTTON_OFF;
	if (buttons[SIDE].down && now - buttons[SIDE].changed_at > BOOT_LOADER_PRESS) {
		/* After any reset but one by software, the chip's boot loader runs
		 * first, and it stays active while this button is held. */
		leds_pause();
		reset_by_watchdog();
	}
	top = scan_button(TOP, BUTTON_TOP, BUTTON_TOP_LONG, now);
	side = scan_button(SIDE, BUTTON_SIDE, BUTTON_SIDE_LONG, now);
	return top != BUTTON_NONE ? top : side;
}

/* ---- power */

/* Ends the sleep in board_power_off. All that is left to do is to clear the flag. */
__INTERRUPT
__HIGH_CODE
void GPIOA_IRQHandler(void)
{
	GPIOA_ClearITFlagBit(PIN_TOP | PIN_CHARGING);
}

/* The shutdown sequence comes from FOSSASIA badgemagic-firmware (Apache-2.0, see
 * NOTICE). */
void board_power_off(void)
{
	bool charging = board_charging();

	/* Any interrupt would end the sleep at once. */
	radio_lock();
	radio_off();
	usb_off();	/* the host would wait for answers */
	leds_pause();
	PFIC_DisableIRQ(TMR0_IRQn);
	clock_power_off();
	/* Otherwise a button that is still held would switch the badge on again. */
	for (int released = 0; released < 10; released++) {
		sense_top();
		if (is_down(TOP) || is_down(SIDE))
			released = 0;
		DelayMs(10);
		board_feed_watchdog();
	}
	board_watchdog(false);

	GPIOA_ModeCfg(GPIO_Pin_All, GPIO_ModeIN_Floating);
	GPIOB_ModeCfg(GPIO_Pin_All, GPIO_ModeIN_Floating);
	GPIOA_ModeCfg(PIN_TOP, top_is_active_low() ? GPIO_ModeIN_PU : GPIO_ModeIN_PD);
	DelayMs(PULL_SETTLE);
	GPIOA_ITModeCfg(PIN_TOP, top_is_active_low() ? GPIO_ITMode_FallEdge : GPIO_ITMode_RiseEdge);
	/* Plugging in USB switches the badge on. If it is plugged in already, this
	 * pin would do so at once. */
	if (!charging) {
		GPIOA_ModeCfg(PIN_CHARGING, GPIO_ModeIN_PU);
		GPIOA_ITModeCfg(PIN_CHARGING, GPIO_ITMode_FallEdge);
	}
	GPIOA_ClearITFlagBit(PIN_TOP | PIN_CHARGING);
	PFIC_EnableIRQ(GPIO_A_IRQn);
	PWR_PeriphWakeUpCfg(ENABLE, RB_SLP_GPIO_WAKE, Long_Delay);
	LowPower_Shutdown(0);
}

/* ---- flash */

/* The longest time to write one packet, in milliseconds. An erase takes 17, which is
 * longer than most pauses of the radio: Bluetooth packets are lost, and sent again. */
#define FLASH_WRITE_TIME 5

/* While flash is erased or written, no code can run from it. The vendor's routine
 * behind the FLASH_ and EEPROM_ macros therefore runs from RAM and masks all
 * interrupts itself. The LEDs have to be dark by then, as nothing switches them.
 * Interrupts are masked here already, so that the radio does not use the pause. */
static uint32_t flash_begin(void)
{
	uint32_t enabled;

	radio_wait_for_pause(FLASH_WRITE_TIME);
	leds_pause();
	SYS_DisableAllIrq(&enabled);
	return enabled;
}

static void flash_end(uint32_t enabled)
{
	SYS_RecoverIrq(enabled);
	leds_resume();
	board_feed_watchdog();
}

void board_flash_erase(uint32_t address)
{
	uint32_t enabled = flash_begin();

	FLASH_ROM_ERASE(address, EEPROM_BLOCK_SIZE);
	flash_end(enabled);
}

void board_flash_write(uint32_t address, const uint8_t *data, uint32_t len)
{
	uint32_t words[PACKET / 4];

	while (len) {
		uint32_t part = len < sizeof(words) ? len : sizeof(words);
		uint32_t enabled;

		memset(words, 0xFF, sizeof(words));
		memcpy(words, data, part);
		enabled = flash_begin();
		FLASH_ROM_WRITE(address, words, (part + 3) & ~3u);
		flash_end(enabled);
		address += part;
		data += part;
		len -= part;
	}
}

/* Runs from RAM, because it overwrites the code in flash, and never returns to it. */
__HIGH_CODE
__attribute__((noreturn, noinline))
static void replace_firmware(uint32_t from, uint32_t len)
{
	uint32_t buffer[EEPROM_PAGE_SIZE / 4];
	uint32_t end = (len + EEPROM_PAGE_SIZE - 1) & ~(EEPROM_PAGE_SIZE - 1u);

	/* The start comes last. If the power fails before that, the chip has no half
	 * firmware to run, and its boot loader can wait for a new one. */
	FLASH_ROM_ERASE(0, EEPROM_BLOCK_SIZE);
	for (uint32_t at = end; at;) {
		R8_WDOG_COUNT = 0;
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

void board_install(uint32_t from, uint32_t len)
{
	uint32_t enabled;

	leds_pause();
	SYS_DisableAllIrq(&enabled);
	usb_off();	/* so that the host notices the restart */
	replace_firmware(from, len);
}

/* ---- start and main loop */

void board_init(void)
{
	SetSysClock(CLK_SOURCE_PLL_60MHz);
	board_watchdog(true);
	SysTick->CMP = ~0ULL;
	SysTick->CTLR = SysTick_CTLR_INIT | SysTick_CTLR_STCLK | SysTick_CTLR_STE;
	buttons_init();
	battery_init();
	crypto_init();
	/* Before any interrupt is enabled, which would disturb its measurement. */
	clock_init();
	board_feed_watchdog();
	leds_init();
	usb_init();
	radio_init();
	board_feed_watchdog();
}

static volatile bool woken;

__HIGH_CODE
void board_wake(void)
{
	woken = true;
}

/* The LED interrupt ends a __WFI up to 30 times in a millisecond. If the main loop ran
 * every time, that would take more power than drawing the picture. */
__HIGH_CODE
static void sleep(void)
{
	uint32_t began_at = (uint32_t)SysTick->CNT;

	while (!woken && (uint32_t)SysTick->CNT - began_at < FREQ_SYS / 1000)
		__WFI();
	woken = false;
}

void board_poll(void)
{
	board_feed_watchdog();
	clock_poll();
	usb_poll();
	sleep();
}

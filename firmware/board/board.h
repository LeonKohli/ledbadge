/* What is still in C, and what it calls in src/clock.rs. */
#ifndef BOARD_H
#define BOARD_H

#include <stdbool.h>
#include <stdint.h>

/* CPU cycles since the start, 60 million a second. */
uint64_t board_cycles(void);
/* Replaces a page of the data flash with six words. */
void flash_save_data(uint32_t address, const void *words);

void clock_init(void);
/* Local time in milliseconds since 2020. Returns false if it was never set. */
bool clock_get(uint64_t *millis);
void clock_set(uint64_t millis);
void clock_poll(void);
void clock_power_off(void);

#endif

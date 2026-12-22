/* AES and random numbers for the encryption of Bluetooth. The elliptic curve is in
 * p256-m/.
 *
 * WCH does not document the AES unit. The registers and their use come from the
 * AES example in https://github.com/cnlohr/ch32fun (MIT, see NOTICE). */
#include "CH58x_common.h"
#include "board.h"
#include "p256-m.h"
#include "radio_registers.h"

#define AES(number) REGISTER(0x4000C300, number)
#define AES_CONTROL AES(0)
#define AES_START 1u
#define AES_RESET 0x100u
#define AES_DATA(word) AES(6 + (word))
#define AES_KEY(word) AES(10 + (word))

#define BLOCK_WORDS 4
/* The lowest bits of a sample of the battery voltage are noise. This is many
 * times more than the 128 bits that are needed. */
#define NOISE_SAMPLES 4096

__HIGH_CODE
void crypto_encrypt(const uint32_t key[BLOCK_WORDS], const uint32_t block[BLOCK_WORDS],
		    uint32_t encrypted[BLOCK_WORDS])
{
	AES_CONTROL = AES_RESET;
	AES_CONTROL = 0;
	for (unsigned i = 0; i < BLOCK_WORDS; i++) {
		AES_KEY(i) = key[i];
		AES_DATA(i) = block[i];
	}
	AES_CONTROL |= AES_START;
	while (AES_CONTROL & AES_START)
		;
	for (unsigned i = 0; i < BLOCK_WORDS; i++)
		encrypted[i] = AES_DATA(i);
}

static uint32_t random_key[BLOCK_WORDS];

/* Condenses the noise with a CBC-MAC. */
void crypto_init(void)
{
	static const uint32_t fixed_key[BLOCK_WORDS];

	for (unsigned i = 0; i < NOISE_SAMPLES; i++) {
		uint32_t sample = ADC_ExcutSingleConver();

		random_key[i % BLOCK_WORDS] ^= sample << 20 ^ (uint32_t)board_cycles();
		if (i % BLOCK_WORDS == BLOCK_WORDS - 1)
			crypto_encrypt(fixed_key, random_key, random_key);
	}
}

/* Replaces the key each time, so that later nobody can calculate what the numbers
 * were ("fast key erasure"). */
void crypto_random(uint32_t random[BLOCK_WORDS])
{
	uint32_t block[BLOCK_WORDS] = { 1, (uint32_t)board_cycles() };

	crypto_encrypt(random_key, block, random);
	block[0] = 2;
	crypto_encrypt(random_key, block, random_key);
}

/* For p256_gen_keypair, which runs in the main loop. */
int p256_generate_random(uint8_t *output, unsigned output_size)
{
	uint32_t random[BLOCK_WORDS];

	for (unsigned at = 0; at < output_size; at += sizeof(random)) {
		unsigned rest = output_size - at;

		radio_lock();
		crypto_random(random);
		radio_unlock();
		memcpy(output + at, random, rest < sizeof(random) ? rest : sizeof(random));
	}
	return 0;
}

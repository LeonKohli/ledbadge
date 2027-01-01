/* Derived from the Link.ld of WCH and FOSSASIA, see NOTICE. */
ENTRY( _start )

MEMORY
{
	FLASH (rx) : ORIGIN = 0x00000000, LENGTH = 120K	/* FIRMWARE_MAX in core/src/storage.rs */
	RAM (xrw) : ORIGIN = 0x20003800, LENGTH = 32K
}

SECTIONS
{
	.init :
	{
		. = ALIGN(4);
		KEEP(*(SORT_NONE(.init)))
		. = ALIGN(4);
	} >FLASH AT>FLASH
	
    .highcodelalign : 
    {       
        . = ALIGN(4);
        PROVIDE(_highcode_lma = .); 
    } >FLASH AT>FLASH 
    
    .highcode : 
    {
        . = ALIGN(4);
        PROVIDE(_highcode_vma_start = .);
        *(.vector);
        *(.highcode);
        *(.highcode.*);
        /* The flash is far slower than the processor, so what runs for every
         * pixel is in the RAM too, here or as an overlay. The patterns match mangled
         * names: a module or function follows the length of its name. If one of them
         * matches nothing, for example after a rename, its ASSERT fails. */
        hot_math = .; *(.text.*badge_core4math*); ASSERT(. > hot_math, "nothing matches hot_math");
        hot_tables = .; *(.rodata.*badge_core4math*); ASSERT(. > hot_tables, "nothing matches hot_tables");
        hot_light = .; *(.text.*badge_core6canvas*9add_light*); ASSERT(. > hot_light, "nothing matches hot_light");
        hot_splat = .; *(.text.*badge_core6canvas*5splat*); ASSERT(. > hot_splat, "nothing matches hot_splat");
        hot_overlay = .; *(.text.*badge_core6canvas*18draw_name_in_front*); ASSERT(. > hot_overlay, "nothing matches hot_overlay");
        hot_sample = .; *(.text.*badge_core6canvas12sample_light*); ASSERT(. > hot_sample, "nothing matches hot_sample");
        hot_level = .; *(.text.*badge_core6canvas8level_of*); ASSERT(. > hot_level, "nothing matches hot_level");
        hot_unpack = .; *(.text.*badge_core6canvas6unpack*); ASSERT(. > hot_unpack, "nothing matches hot_unpack");
        /* The radio has only 150 us to answer a packet. */
        hot_link = .; *(.text.*badge_ble4linkNt*); ASSERT(. > hot_link, "nothing matches hot_link");
        hot_cipher = .; *(.text.*badge_ble6cipher*); ASSERT(. > hot_cipher, "nothing matches hot_cipher");
        /* Pieces that the compiler cuts out of several functions, the ones above included. */
        hot_outlined = .; *(.text.OUTLINED_FUNCTION_*); ASSERT(. > hot_outlined, "nothing matches hot_outlined");
        hot_curve = .; *(.text.u288_muladd .text.m256_mul .text.u256_add .text.u256_sub .text.u256_cmov); ASSERT(. > hot_curve, "nothing matches hot_curve");
        hot_advertising = .; *(.text.*badge_ble11advertising*); ASSERT(. > hot_advertising, "nothing matches hot_advertising");
        hot_airtime = .; *(.text.*badge_ble5radio*); ASSERT(. > hot_airtime, "nothing matches hot_airtime");
        hot_leds = .; *(.text._RNvNtCs*14badge_firmware4leds* .text._RNvM*NtCs*14badge_firmware4leds*); ASSERT(. > hot_leds, "nothing matches hot_leds");
        hot_radio = .; *(.text._RNvNtCs*14badge_firmware5radio*); ASSERT(. > hot_radio, "nothing matches hot_radio");
        hot_aes = .; *(.text._RNvNtCs*14badge_firmware6crypto*); ASSERT(. > hot_aes, "nothing matches hot_aes");
        hot_memset = .; *(.text.*compiler_builtins3mem6memset*); ASSERT(. > hot_memset, "nothing matches hot_memset");
        *(.text.memcpy .text.memset .text.*compiler_builtins3mem6memcpy* .text.*compiler_builtins3mem6memcmp*);
		. = ALIGN(4); 
    } >RAM AT>FLASH

    /* Runs while the flash cannot be read, so NOCROSSREFS_TO below refuses calls and
     * constants that lie there. */
    .flash_writing :
    {
        *(.text.*badge_firmware5flash10controller*)
        *(.flash_writing.*)
        . = ALIGN(4);
        PROVIDE(_highcode_vma_end = .);
    } >RAM AT>FLASH
    ASSERT(SIZEOF(.flash_writing) > 0, "nothing matches flash_writing")

    /* Code that takes turns in the same RAM, see Overlay in core/src/platform.rs.
     * Nothing but the function that loads an overlay may call into it, and never an
     * interrupt. */
    OVERLAY : NOCROSSREFS
    {
        .overlay_pattern { *(.text.*badge_core7pattern3run*); . = ALIGN(4); }
        .overlay_entrance { *(.text.*badge_core6motion*11draw_letter* .text.*badge_core6motion*11draw_pixels* .text.*badge_core4apps8name_tag9shade_all*); . = ALIGN(4); }
        .overlay_film { *(.text.*badge_core4film*4Film4draw* .text.*badge_core4film*4Film12next_picture* .text.*badge_core4film*5learn* .text.*badge_core4film*9next_byte*); . = ALIGN(4); }
        .overlay_eyes { *(.text.*badge_core4apps4eyes*4Face4draw*); . = ALIGN(4); }
        .overlay_letters { *(.text.*badge_core6effect7letters*); . = ALIGN(4); }
        .overlay_simulations { *(.text.*badge_core6effect11simulations*); . = ALIGN(4); }
        .overlay_shapes { *(.text.*badge_core6effect6shapes*); . = ALIGN(4); }
        .overlay_fields { *(.text.*badge_core6effect6fields*); . = ALIGN(4); }
    } >RAM AT>FLASH
    overlay_ram = ADDR(.overlay_pattern);
    ASSERT(SIZEOF(.overlay_pattern) > 0, "nothing matches overlay_pattern")
    ASSERT(SIZEOF(.overlay_entrance) > 0, "nothing matches overlay_entrance")
    ASSERT(SIZEOF(.overlay_film) > 0, "nothing matches overlay_film")
    ASSERT(SIZEOF(.overlay_eyes) > 0, "nothing matches overlay_eyes")
    ASSERT(SIZEOF(.overlay_letters) > 0, "nothing matches overlay_letters")
    ASSERT(SIZEOF(.overlay_simulations) > 0, "nothing matches overlay_simulations")
    ASSERT(SIZEOF(.overlay_shapes) > 0, "nothing matches overlay_shapes")
    ASSERT(SIZEOF(.overlay_fields) > 0, "nothing matches overlay_fields")

	.text :
	{
		. = ALIGN(4);
		*(.text)
		*(.text.*)
		*(.rodata)
		*(.rodata*)
		. = ALIGN(4);
		overlays = .;
		LONG(LOADADDR(.overlay_pattern))
		LONG(LOADADDR(.overlay_entrance))
		LONG(LOADADDR(.overlay_film))
		LONG(LOADADDR(.overlay_eyes))
		LONG(LOADADDR(.overlay_letters))
		LONG(LOADADDR(.overlay_simulations))
		LONG(LOADADDR(.overlay_shapes))
		LONG(LOADADDR(.overlay_fields))
		LONG(LOADADDR(.overlay_fields) + SIZEOF(.overlay_fields))
	} >FLASH AT>FLASH 

	.dlalign :
	{
		. = ALIGN(4); 
		PROVIDE(_data_lma = .);
	} >FLASH AT>FLASH

	.data :
	{
		. = ALIGN(4); 
		PROVIDE(_data_vma = .);
    	*(.data .data.*)
		. = ALIGN(8);
    	PROVIDE( __global_pointer$ = . + 0x800 );
    	*(.sdata .sdata.*)
    	. = ALIGN(8);
    	*(.srodata.cst16)
    	*(.srodata.cst8)
    	*(.srodata.cst4)
    	*(.srodata.cst2)
    	*(.srodata .srodata.*)
    	. = ALIGN(4);
		PROVIDE( _edata = .);
	} >RAM AT>FLASH

	/* .data is the last section with content. */
	_image_size = LOADADDR(.data) + SIZEOF(.data);

	.bss :
	{
		. = ALIGN(4);
		PROVIDE( _sbss = .);
  	    *(.sbss*)
		*(.bss*)
		*(COMMON*)
		. = ALIGN(4);
		PROVIDE( _ebss = .);
	} >RAM AT>FLASH

	.noinit (NOLOAD) :
	{
		. = ALIGN(4);
		*(.noinit*)
	} >RAM

	PROVIDE( _end = . );
	
	.stack ORIGIN(RAM)+LENGTH(RAM) :
	{
		. = ALIGN(4);
		PROVIDE(_eusrstack = . );
	} >RAM

	/* The main loop takes 5.4K of the stack, most of it for the Badge. A press that
	 * comes as a request needs up to 2.8K more, and the interrupts 1.5K while a phone
	 * pairs. */
	ASSERT(_eusrstack - _end >= 10K, "too little RAM is left for the stack. If an overlay has grown, split it, see Overlay in core/src/platform.rs")
}

NOCROSSREFS_TO(.text .flash_writing)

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
		_sinit = .;
		. = ALIGN(4);
		KEEP(*(SORT_NONE(.init)))
		. = ALIGN(4);
		_einit = .;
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
		KEEP(*(SORT_NONE(.vector_handler)))
        *(.highcode);
        *(.highcode.*);
        /* The flash is far slower than the processor, so what runs for every
         * pixel is in the RAM too. The patterns match mangled names: a module
         * or function follows the length of its name. If one of them matches
         * nothing, for example after a rename, its symbol equals the next one,
         * and the first ASSERT below fails. */
        hot_math = .; *(.text.*badge_core4math*);
        hot_pattern = .; *(.text.*badge_core7pattern3run*);
        hot_letter = .; *(.text.*badge_core6motion*11draw_letter*);
        hot_pixels = .; *(.text.*badge_core6motion*11draw_pixels*);
        hot_light = .; *(.text.*badge_core6canvas*9add_light*);
        hot_splat = .; *(.text.*badge_core6canvas*5splat*);
        hot_overlay = .; *(.text.*badge_core6canvas*18draw_name_in_front*);
        hot_sample = .; *(.text.*badge_core6canvas12sample_light*);
        hot_level = .; *(.text.*badge_core6canvas8level_of*);
        hot_warp = .; *(.text.*badge_core6effect4warp*);
        hot_react = .; *(.text.*badge_core6effect5react*);
        hot_escape = .; *(.text.*badge_core6effect6escape*);
        hot_heat = .; *(.text.*badge_core6effect7heat_at*);
        hot_unpack = .; *(.text.*badge_core6canvas6unpack*);
        /* The radio has only 150 us to answer a packet. */
        hot_link = .; *(.text.*badge_ble4linkNt*);
        hot_cipher = .; *(.text.*badge_ble6cipher*);
        hot_curve = .; *(.text.u288_muladd);
        hot_advertising = .; *(.text.*badge_ble11advertising*);
        hot_airtime = .; *(.text.*badge_ble5radio*);
        hot_received = .; *(.text.ble_received);
        hot_sent = .; *(.text.ble_sent);
        hot_end = .;
        *(.text.memcpy .text.memset .text.*compiler_builtins3mem6memcpy*);
		. = ALIGN(4); 
        PROVIDE(_highcode_vma_end = .);
    } >RAM AT>FLASH
     
	.text :
	{
		. = ALIGN(4);
		KEEP(*(SORT_NONE(.handle_reset)))
		*(.text)
		*(.text.*)
		*(.rodata)
		*(.rodata*)
  *(.sdata2.*)
		*(.glue_7)
		*(.glue_7t)
		*(.gnu.linkonce.t.*)
		. = ALIGN(4);
	} >FLASH AT>FLASH 

	PROVIDE( _etext = . );
	PROVIDE( _eitcm = . );	

	.dalign    : 
	{
		. = ORIGIN(RAM) + MAX(0x800 , SIZEOF(.highcode));
	} >RAM AT>FLASH	

	.dlalign :
	{
		. = ALIGN(4); 
		PROVIDE(_data_lma = .);
	} >FLASH AT>FLASH

	.data :
	{
		. = ALIGN(4); 
		PROVIDE(_data_vma = .);
    	*(.gnu.linkonce.r.*)
    	*(.data .data.*)
    	*(.gnu.linkonce.d.*)
		. = ALIGN(8);
    	PROVIDE( __global_pointer$ = . + 0x800 );
    	*(.sdata .sdata.*)
    	*(.gnu.linkonce.s.*)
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
        *(.gnu.linkonce.sb.*)
		*(.bss*)
     	*(.gnu.linkonce.b.*)		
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
	PROVIDE( end = . );
	
	.stack ORIGIN(RAM)+LENGTH(RAM) :
	{
		. = ALIGN(4);
		PROVIDE(_eusrstack = . );
	} >RAM

	/* See the comment on the patterns in .highcode. */
	ASSERT(hot_math < hot_pattern && hot_pattern < hot_letter && hot_letter < hot_pixels &&
	       hot_pixels < hot_light && hot_light < hot_splat && hot_splat < hot_overlay &&
	       hot_overlay < hot_sample && hot_sample < hot_level && hot_level < hot_warp && hot_warp < hot_react && hot_react < hot_escape && hot_escape < hot_heat && hot_heat < hot_unpack && hot_unpack < hot_link && hot_link < hot_cipher && hot_cipher < hot_curve && hot_curve < hot_advertising &&
	       hot_advertising < hot_airtime && hot_airtime < hot_received && hot_received < hot_sent &&
	       hot_sent < hot_end,
	       "a function that belongs in the RAM was not found, see .highcode")

	/* The main loop takes 5.4K of the stack, most of it for the Badge. A press that
	 * comes as a request needs up to 2.8K more, and the interrupts 1.5K while a phone
	 * pairs. */
	ASSERT(_eusrstack - _end >= 10K, "too little RAM is left for the stack")
}

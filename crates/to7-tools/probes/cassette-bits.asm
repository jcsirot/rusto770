; What the cassette reader puts on the MC6846's port, sampled eight times a
; bit.
;
; The pin does not carry the tape's waveform. It carries what the recorder's
; own demodulator makes of it -- MAME's `to7_get_cassette` counts the
; transitions in a window and thresholds them -- so what this records is a
; string of 0s and 1s whose *widths* are the measurement. A bit of tape is
; 1111 cycles and a sample is taken every 138, so a bit should come back as
; eight samples of the same level, give or take the one that lands on an edge.
;
; The motor comes first, because nothing moves without it: `CA2` an output in
; set/reset mode driven low, which `to7_set_cassette_motor` reads as ENABLED.
;
; Then the program waits for the first low. Everything before it is the
; synchronisation run MAME's loader puts at the head of a tape -- a thousand
; one-bits, more than a second of it -- and the exact cycle it ends on is not
; the same on the two machines. It does not have to be: the samples are taken
; *from that edge*, so both runs are in phase with the tape rather than with
; each other's clocks, and the comparison is between two readings of the same
; stretch of tape.
;
; A sample is one bit and a byte of the buffer is eight of them, most
; significant first. The sentinel in B is what counts them: a 1 shifted in at
; the bottom and rolled left eight times comes out in the carry, so nothing
; has to hold a counter.
;
; Which register holds what is not a matter of taste here. **LEAX and LEAY set
; Z; LEAS and LEAU set nothing at all** -- the datasheet's one asymmetry in
; that group, and the first version of this program had its delay loop on U
; and spun for ever on a stale Z. So the two counted-down registers are X and
; Y, and the buffer pointer, which is only ever auto-incremented, is U.
;
; $6000-$60FF is the monitor's system page and is left alone, as in the other
; probes.

        org   $6100

start:  lda   #$34          ; CA2 output, set/reset, level low: motor on
        sta   $E7CA

wait:   lda   $E7C3         ; wait out the synchronisation run
        bmi   wait

        ldu   #buffer
        ldy   #32           ; bytes of packed samples

byte:   ldb   #$01          ; the sentinel
bit:    lda   $E7C3         ; 5   the cassette bit is bit 7
        rola                ; 2   into the carry
        rolb                ; 2   into the byte, and the sentinel out
        bcs   store         ; 3
        ldx   #15           ; 3   the pause that sets the sampling period
pause:  leax  -1,x          ; 5   LEAX sets Z, which is why it is not LEAU
        bne   pause         ; 3
        bra   bit           ; 3   -- 138 cycles a sample, eight to the bit

store:  stb   ,u+
        leay  -1,y
        bne   byte

; The spin the debugger script breaks on.
done:   bra   done

        org   $7000
buffer: rmb   32            ; 256 samples, a bit each

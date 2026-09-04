; That the video signal's edge reaches the CPU, end to end.
;
; The wire, CA1, the IRQA1 flag, FIRQ, the vector and the handler -- the whole
; path, rather than the video device on its own.
;
; # The vector goes through RAM
;
; The monitor's FIRQ vector at $FFF6 is $FB6B, and $FB6B holds `6E 9F 60 23`:
; `JMP [$6023]`. The ROM jumps through a RAM vector, so a handler is installed
; by writing its address at $6023 -- which is a segment of this program like
; any other, and needs nothing special from the tool. The monitor never runs
; here, so nothing else ever writes that word.
;
; # Four things to get right, and each one is a trap
;
; * CRA bit 2 selects the peripheral register at $E7C8 rather than the
;   direction register. It is clear at reset.
; * CRA bits 0 and 1 enable the interrupt and choose the edge. The handler
;   flips bit 1 so that successive interrupts alternate, which proves the edge
;   selection works and not merely the enable.
; * The handler must read $E7C8 to clear IRQA1. There is no acknowledge bit:
;   the read is the acknowledgement, and a handler that forgets re-enters for
;   ever.
; * A FIRQ frame is three bytes, not twelve. A is pushed and pulled here; B and
;   X carry the sample count and the write pointer from one interrupt to the
;   next, on purpose.

        org   $6023
        fdb   handler       ; the monitor's FIRQ indirection

        org   $6100

start:  lds   #stack
        clr   $E7CA         ; interrupts off while the port is set up, and
                            ; CRA bit 2 clear, so $E7C8 is the direction
                            ; register for the line below
        clr   $E7C8         ; DDRA = 0: every pin an input
        lda   #$05          ; bit 2: $E7C8 is the peripheral register now
                            ; bit 0: CA1 may interrupt
                            ; bit 1 clear: on the high-to-low transition
        sta   $E7CA
        lda   $E7C8         ; and the read that clears a flag already set
        ldx   #buffer
        clrb
        andcc #$BF          ; F down. I stays up: nothing else may interrupt.

; Three cycles, so an edge is located to within three.
spin:   bra   spin

; Where the last interrupt sends us, by rewriting the PC its frame carries.
done:   bra   done

; The handler.
handler: pshs a
        lda   $E7CA         ; the control register, IRQA1 and the edge bit
        sta   ,x+           ; included -- read before the acknowledgement
        lda   $E7E4
        sta   ,x+
        lda   $E7E5
        sta   ,x+
        lda   $E7C8         ; THE acknowledgement. There is no other.
        lda   $E7CA
        eora  #$02          ; the other edge next time
        sta   $E7CA
        incb
taken:  cmpb  #12           ; six frames: both edges of each
        beq   last
        puls  a
        rti

; The twelfth. S points at the saved A; after the pull it points at CC, and the
; PC the frame carries is the two bytes above it -- three bytes in all, which
; is the whole point of this arm.
last:   puls  a
        ldy   #done
        sty   1,s
        rti

        org   $7000
buffer: rmb   36            ; 12 samples of 3 bytes

        org   $7200
stack:

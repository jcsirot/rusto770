; The keyboard matrix: where a held key shows up in an eight-row scan.
;
; The problem this program exists to solve is synchronisation. With no key
; pressed every row reads the same byte, so a scan of an idle machine
; distinguishes nothing -- not the row inversion, not the polarity, not even
; whether the selection works. A key has to be down. But a key cannot be put
; down on the same cycle on both machines: on ours it is a field, on MAME's it
; is a human on a keyboard.
;
; So the program waits, and records nothing while it waits. It scans the eight
; rows over and over and throws every scan away until one of them is not
; uniform; from that scan on it records four consecutive scans and stops. On
; MAME a human holds a key, the wait ends when they press it; on ours the key
; is held from the start and the wait ends immediately. **Both buffers then
; hold the same thing** -- four eight-row scans with that key down -- and the
; comparison is byte for byte again. The waiting is outside the recorded data,
; which is the whole trick.
;
; The trigger is "the eight bytes are not all equal" rather than "a byte is not
; $FF", because the idle value is one of the things being measured and a
; trigger that assumed it would decide the answer in advance.
;
; The timeout is the counter in X: a run with nobody at the keyboard reaches
; its spin with the buffer still holding the fill byte, and says so, instead of
; hanging until MAME's ceiling kills it and leaves no dump.
;
; $6000-$60FF is the monitor's system page and is left alone, as in the other
; probes.

        org   $6100

; DDRB is $07, not $FF: the RAM bank select is the complement of port B's top
; five direction bits, so a wider direction register would move the bank at
; $A000 while scanning the keyboard. $07 leaves it at "none selected".
start:  lds   #stack
        clr   $E7CA         ; CRA: the data address is DDRA
        clr   $E7C8         ; port A is all inputs
        lda   #$04
        sta   $E7CA         ; CRA: the data address is port A
        clr   $E7CB         ; CRB: the data address is DDRB
        lda   #$07
        sta   $E7C9         ; the three row-select bits are outputs
        lda   #$04
        sta   $E7CB         ; CRB: the data address is port B

; Wait for a scan that is not uniform. The timeout is two counters: X counts
; scans down from 50 000 and `tries` counts how many times X may be reloaded,
; which puts the whole wait at 200 000 scans -- something over twenty seconds
; of a throttled MAME, and time enough for a human to reach the keyboard.
        lda   #4
        sta   tries
again:  ldx   #50000
wait:   bsr   scan
        ldy   #row
        lda   ,y+           ; the first selection's byte, whatever it is
        ldb   #7
same:   cmpa  ,y+
        bne   caught        ; a selection answered differently: a key is down
        decb
        bne   same
        leax  -1,x
        bne   wait
        dec   tries
        bne   again
        bra   done          ; timed out: the buffer still holds the fill byte

; A key is down. Record the scan that caught it and three more after it.
;
; The count of scans left lives in memory rather than in B, because `scan`
; below uses B for its own selection counter and would eat it -- which it did,
; and the program scanned for ever without ever filling the buffer.
caught: ldx   #buffer
scans:  lda   #4
        sta   left
copy:   ldy   #row
        ldb   #8
byte:   lda   ,y+
        sta   ,x+
        decb
        bne   byte
        dec   left
        beq   done
        bsr   scan
        bra   copy

; The spin the debugger script breaks on.
done:   bra   done

; One pass over the matrix: selection 0 to 7 onto port B, port A read back
; into `row` in that order. The buffer therefore holds selections and not row
; numbers -- the inversion between the two is what the comparison is for.
scan:   ldy   #row
        clrb
next:   stb   $E7C9
        lda   $E7C8
        sta   ,y+
        incb
        cmpb  #8
        bne   next
        rts

        org   $6F00
row:    rmb   8             ; one scan, before it is known to be worth keeping
tries:  rmb   1             ; the outer half of the timeout
left:   rmb   1             ; scans still to record, once a key is down
        rmb   54
stack:  rmb   1             ; the stack grows down from here, into the gap

        org   $7000
buffer: rmb   32            ; 4 scans of 8 selections

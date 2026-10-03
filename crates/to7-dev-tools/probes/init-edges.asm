; Where the gate array's INIT bit changes, against the beam counter beside it.
;
; No PIA, no interrupt, no stack: the video device is asked directly. The two
; halves of the wait loop are unrolled so that nothing has to be remembered
; between them, which is why this program never touches S.
;
; A sample is three bytes -- the register that ended the wait, then the beam
; counter's high and low halves. The level is recorded rather than inferred,
; so the first sample says which edge the run started on. The two counter
; halves are read ten cycles apart and are therefore a snapshot with a known
; skew, not an instant; that costs nothing, because the same program runs on
; both machines and the comparison is between two runs of it.
;
; $6000-$60FF is the monitor's system page and is left alone: the FIRQ probe
; next door installs a handler at $6023 and the two want the same map.

        org   $6100

start:  ldx   #buffer
count:  ldb   #12           ; six frames: two transitions in each

; INIT is low at power-on. Wait for it to rise, and sample the byte that
; ended the wait -- A already holds it.
wlo:    lda   $E7E7
        bpl   wlo
        sta   ,x+
        lda   $E7E4
        sta   ,x+
        lda   $E7E5
        sta   ,x+
        decb
        beq   done

; And now it is high. Wait for it to fall.
whi:    lda   $E7E7
        bmi   whi
        sta   ,x+
        lda   $E7E4
        sta   ,x+
        lda   $E7E5
        sta   ,x+
        decb
        bne   wlo

; The spin the debugger script breaks on.
done:   bra   done

        org   $7000
buffer: rmb   36            ; 12 samples of 3 bytes

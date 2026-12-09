; Y routine example (textual assembly tier)
; Starts a worker Y routine that returns 42 in parallel, then awaits it.
; Run with: ys run-asm test/test_routine.asm   (exits 1 on success)

.fn __init__@0
    yr _fn_worker 0        ; start the routine in parallel -> YrRef
    await                  ; wait for it, push its return value (42)
    const 42
    eq
    jz fail
    const_1
    ret
fail:
    const_0
    ret
.endfn

.fn _fn_worker
    const 42
    ret
.endfn

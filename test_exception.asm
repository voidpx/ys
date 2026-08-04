.fn __fn_inner_func
const "Error from inner_func"
throw
const null
ret
.endfn

.fn __fn_middle_func
call __fn_inner_func 0
pop
const null
ret
.endfn

.fn __fn_outer_func
call __fn_middle_func 0
pop
const null
ret
.endfn

.fn __main
call __fn_outer_func 0
pop
halt 0
.endfn

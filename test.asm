.fn main
 closure f1
 call 0
 store 0
 const 1
 const 3
 load 0
 call 2

 halt
.endfn

.fn f1
  const 10
  store 0
  const 11
  store 1
  closure _fn_f l 0 l 1
  ret
.endfn

.fn _fn_f
  load 0
  load 1
  add
  store 2
  load_upvalue 0
  load_upvalue 1
  add
  load 2
  add
  ret
.endfn

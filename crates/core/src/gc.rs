use std::sync::Arc;

use crate::{heap::Heap, rt::{Frame, Value}, yr::YsRoutine};


pub fn scan_yr(yr: &Arc<YsRoutine>) {
    let s = yr.state();
    s.stack.data.iter().for_each(|v| mark_value(*v));
    s.call_stack.frames.iter().for_each(|f| {
        f.local_variables.iter().for_each(|l| mark_value(l.0));
        match &f.frame {
            Frame::NativeMethodFrame(nf) => {
                mark_value(nf.this);
            }
            Frame::YsCallFrame(yf) => {
                if let Some(c) = yf.closure {
                    mark_value(c);
                }
            }
        }
    });
    mark_value(yr.state().callable);
    yr.state().args.iter().for_each(|a| mark_value(*a));
    if let Some(v) = yr.state().ret_value {
        mark_value(v);
    }

}

pub fn swipe(heap: &Heap) {
    heap.swipe();
}

pub fn mark_value(v: Value) {
    if !v.is_heap_obj() {
        return
    }
    let o = v.get_heap_obj::<()>().unwrap();
    if o.gc_marked {
        return;
    }
    o.gc_marked = true;
    let t = v.get_obj_type().unwrap();
    if let Some(f) = t.gc_mark {
        let _ = f(v);
    }


}
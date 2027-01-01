//! The loudspeaker of a Mac, spoken to directly. Through another program a click was heard a good while after the hand;
//! this way the machine asks for the next hundredth of a second itself, and gets what there is at that moment.

use std::{
    collections::VecDeque,
    ffi::c_void,
    ptr,
    sync::{mpsc, Mutex},
};

#[repr(C)]
struct What(u32, u32, u32, u32, u32);
/// 48 000 times a second, two whole numbers of 16 bits.
#[repr(C)]
struct Form(f64, u32, u32, u32, u32, u32, u32, u32, u32);
#[repr(C)]
struct Piece {
    channels: u32,
    bytes: u32,
    at: *mut i16,
}
#[repr(C)]
struct Pieces {
    n: u32,
    first: Piece,
}
type Ask = extern "C" fn(*mut c_void, *mut u32, *const c_void, u32, u32, *mut Pieces) -> i32;
#[repr(C)]
struct Asked(Ask, *mut c_void);

#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn AudioComponentFindNext(after: *mut c_void, what: *const What) -> *mut c_void;
    fn AudioComponentInstanceNew(c: *mut c_void, unit: *mut *mut c_void) -> i32;
    fn AudioComponentInstanceDispose(unit: *mut c_void) -> i32;
    fn AudioUnitSetProperty(unit: *mut c_void, id: u32, scope: u32, element: u32, data: *const c_void, size: u32) -> i32;
    fn AudioUnitInitialize(unit: *mut c_void) -> i32;
    fn AudioUnitUninitialize(unit: *mut c_void) -> i32;
    fn AudioOutputUnitStart(unit: *mut c_void) -> i32;
    fn AudioOutputUnitStop(unit: *mut c_void) -> i32;
}

/// What waits to be heard.
type Ring = Mutex<VecDeque<i16>>;
/// Never more than this waits (a tenth of a second); then it is cut to less, so that nothing is ever late for long.
const MOST: usize = 9600;
const KEEP: usize = 3840;

extern "C" fn ask(ring: *mut c_void, _: *mut u32, _: *const c_void, _: u32, _: u32, to: *mut Pieces) -> i32 {
    // the unit is stopped before the ring goes, and its one piece has the size that was agreed on
    let (ring, to) = unsafe { (&*(ring as *const Ring), &mut (*to).first) };
    if to.at.is_null() {
        return 0;
    }
    let out = unsafe { std::slice::from_raw_parts_mut(to.at, to.bytes as usize / 2) };
    out.fill(0);
    if let Ok(mut r) = ring.lock() {
        let n = r.len().min(out.len());
        for (o, v) in out.iter_mut().zip(r.drain(..n)) {
            *o = v;
        }
    }
    0
}
struct Unit(*mut c_void, Box<Ring>);
// it is only ever held by one thread at a time
unsafe impl Send for Unit {}
impl Unit {
    fn new() -> Option<Unit> {
        let name = |s: &[u8; 4]| u32::from_be_bytes(*s);
        let what = What(name(b"auou"), name(b"def "), name(b"appl"), 0, 0);
        let form = Form(48_000., name(b"lpcm"), 4 | 8, 4, 1, 4, 2, 16, 0);
        unsafe {
            let c = AudioComponentFindNext(ptr::null_mut(), &what);
            let mut unit = ptr::null_mut();
            if c.is_null() || AudioComponentInstanceNew(c, &mut unit) != 0 || unit.is_null() {
                return None;
            }
            let u = Unit(unit, Default::default());
            let asked = Asked(ask, &*u.1 as *const Ring as *mut c_void);
            let good = AudioUnitSetProperty(unit, 8, 1, 0, &form as *const Form as _, size_of::<Form>() as u32) == 0
                && AudioUnitSetProperty(unit, 23, 1, 0, &asked as *const Asked as _, size_of::<Asked>() as u32) == 0
                && AudioUnitInitialize(unit) == 0
                && AudioOutputUnitStart(unit) == 0;
            good.then_some(u)
        }
    }
}
impl Drop for Unit {
    fn drop(&mut self) {
        unsafe {
            AudioOutputUnitStop(self.0);
            AudioUnitUninitialize(self.0);
            AudioComponentInstanceDispose(self.0);
        }
    }
}
/// The way to the loudspeaker; it is let go when nobody holds the other end any more.
pub fn open() -> Option<mpsc::SyncSender<Vec<i16>>> {
    let u = Unit::new()?;
    let (tx, rx) = mpsc::sync_channel::<Vec<i16>>(12);
    std::thread::spawn(move || {
        let u = u;
        for v in rx {
            let Ok(mut r) = u.1.lock() else { break };
            r.extend(v);
            if r.len() > MOST {
                let n = r.len() - KEEP;
                r.drain(..n);
            }
        }
    });
    Some(tx)
}

#[cfg(test)]
mod tests {
    /// Silent: how soon a piece is taken. Needs a loudspeaker, so it only runs when asked for.
    #[test]
    #[ignore]
    fn taken_soon() {
        use std::time::{Duration, Instant};
        let t = Instant::now();
        let u = super::Unit::new().unwrap();
        println!("opened after {:?}", t.elapsed());
        std::thread::sleep(Duration::from_millis(600));
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(37));
            let t = Instant::now();
            u.1.lock().unwrap().extend([0i16; 8]);
            while !u.1.lock().unwrap().is_empty() {
                assert!(t.elapsed().as_millis() < 200);
                std::thread::sleep(Duration::from_micros(300));
            }
            print!("{:.1} ", t.elapsed().as_secs_f32() * 1000.);
        }
        println!("ms");
    }
}

//! The storage guard.

use super::*;

#[test]
fn refuses_what_would_eat_the_reserve() {
    let root = scratch("refuse");
    let st = Store::open(&root, disk(&root, 1000 * MB, Arc::new(AtomicU64::new(500 * MB))), Some(300 * MB)).unwrap();
    assert_eq!(st.space().unwrap().usable(), 200 * MB);
    let e = st.keep(&item("big"), &detail(&[201 * MB])).unwrap_err();
    assert!(e.contains("201 MB") && e.contains("200 MB"), "{e}");
    assert!(st.kept().is_empty());
    st.keep(&item("fits"), &detail(&[199 * MB])).unwrap();
}

#[test]
fn counts_what_is_already_promised() {
    let root = scratch("promised");
    let st = Store::open(&root, disk(&root, 1000 * MB, Arc::new(AtomicU64::new(500 * MB))), Some(300 * MB)).unwrap();
    st.keep(&item("one"), &detail(&[60 * MB, 60 * MB])).unwrap();
    assert!(st.keep(&item("two"), &detail(&[120 * MB])).is_err(), "each fits alone, but not both");
    st.keep(&item("three"), &detail(&[70 * MB])).unwrap();
    // Asking again for the same thing doesn't promise it twice.
    st.keep(&item("three"), &detail(&[70 * MB])).unwrap();
    assert_eq!(st.space().unwrap().queued, 190 * MB);
}

#[test]
fn refuses_unknown_and_impossible_sizes() {
    let root = scratch("sizes");
    let st = Store::open(&root, disk(&root, 64_000 * MB, Arc::new(AtomicU64::new(0))), None).unwrap();
    assert!(st.keep(&item("unknown"), &detail(&[5, 0])).is_err());
    assert!(st.keep(&item("fat32"), &detail(&[4 << 30])).is_err());
    st.keep(&item("ok"), &detail(&[(4 << 30) - 1])).unwrap();
}

#[test]
fn stops_when_something_else_fills_the_kindle() {
    let root = scratch("fills");
    let other = Arc::new(AtomicU64::new(0));
    let body = data(12 << 20);
    let (o, b) = (other.clone(), body.clone());
    // Space vanishes as the file starts to arrive, after both earlier checks have passed.
    let f = fake(move |_| Answer::File(b.clone()));
    let base = disk(&root, 100 * MB, o.clone());
    let asked = AtomicU64::new(0);
    let sly: Disk = Arc::new(move |p| {
        if asked.fetch_add(1, Ordering::SeqCst) == 4 {
            o.store(75 * MB, Ordering::SeqCst);
        }
        base(p)
    });
    let st = Store::open(&root, sly, Some(20 * MB)).unwrap();
    st.keep(&item("b"), &detail(&[body.len() as u64])).unwrap();
    let e = st.fetch_one(&from(&f.url)).unwrap_err();
    assert!(e.contains("too full"), "{e}");
    let sp = st.space().unwrap();
    assert!(sp.free >= sp.reserve, "the reserve was used: {} < {}", sp.free, sp.reserve);
    assert!(!st.kept()[0].0.done);
    // Room is made, and it carries on from where it was.
    other.store(0, Ordering::SeqCst);
    st.keep(&item("b"), &detail(&[body.len() as u64])).unwrap();
    while st.fetch_one(&from(&f.url)).unwrap() {}
    assert_eq!(std::fs::read(st.local(&item("b"), 0).unwrap()).unwrap(), body);
}

#[test]
fn a_server_cannot_send_more_than_it_said() {
    let root = scratch("more");
    let f = fake(|_| Answer::File(data(3 << 20)));
    // It told us 1 MB; the Kindle has room for 2.
    let st = Store::open(&root, disk(&root, 22 * MB, Arc::new(AtomicU64::new(0))), Some(20 * MB)).unwrap();
    st.keep(&item("b"), &detail(&[1 << 20])).unwrap();
    assert!(st.fetch_one(&from(&f.url)).is_err());
    let sp = st.space().unwrap();
    assert!(sp.free >= sp.reserve);
}

#[test]
fn resumes_after_a_dropped_connection_and_a_restart() {
    let root = scratch("resume");
    let body = data(3 << 20);
    let (b, times) = (body.clone(), AtomicU64::new(0));
    let f = fake(move |_| {
        if times.fetch_add(1, Ordering::SeqCst) == 0 {
            Answer::Cut(b.clone(), 1 << 20)
        } else {
            Answer::File(b.clone())
        }
    });
    let d = disk(&root, 1000 * MB, Arc::new(AtomicU64::new(0)));
    let want = detail(&[body.len() as u64, body.len() as u64]);
    {
        let st = Store::open(&root, d.clone(), Some(MB)).unwrap();
        st.keep(&item("b"), &want).unwrap();
        assert!(st.fetch_one(&from(&f.url)).is_err());
        assert!(st.local(&item("b"), 0).is_none(), "half a file isn't playable");
    }
    let st = Store::open(&root, d, Some(MB)).unwrap();
    st.keep(&item("b"), &want).unwrap();
    while st.fetch_one(&from(&f.url)).unwrap() {}
    for n in 0..2 {
        assert_eq!(std::fs::read(st.local(&item("b"), n).unwrap()).unwrap(), body);
    }
    assert!(st.kept()[0].0.done);
}

#[test]
fn deleting_removes_only_its_own_folder() {
    let root = scratch("delete");
    let f = fake(|_| Answer::File(data(1000)));
    let st = Store::open(&root, disk(&root, 1000 * MB, Arc::new(AtomicU64::new(0))), Some(MB)).unwrap();
    for id in ["../../etc", "keep"] {
        st.keep(&item(id), &detail(&[1000])).unwrap();
    }
    while st.fetch_one(&from(&f.url)).unwrap() {}
    assert!(st.local(&item("../../etc"), 0).unwrap().starts_with(&root));
    st.delete("s1", "../../etc").unwrap();
    assert!(st.local(&item("../../etc"), 0).is_none());
    assert!(st.local(&item("keep"), 0).is_some());
    assert_eq!(st.kept().len(), 1);
}

#[test]
fn measures_a_real_disk() {
    let (total, free) = real_disk()(&std::env::temp_dir()).unwrap();
    assert!(total > 0 && free <= total);
    assert_eq!(default_reserve(3_100 * MB), 310 * MB);
    assert_eq!(default_reserve(1_000 * MB), 250 * MB);
    assert_eq!(default_reserve(32_000 * MB), 1_000 * MB);
}

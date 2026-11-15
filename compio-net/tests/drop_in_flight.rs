//! Dropping a runtime with a receive in flight must leave no op the kernel can
//! complete into memory the program owns again.

#![cfg(unix)]

use std::{
    net::UdpSocket as StdUdpSocket,
    os::fd::{AsRawFd, BorrowedFd},
    thread,
    time::Duration,
};

use compio_net::UdpSocket;
use compio_runtime::Runtime;

/// A child process between `fork` and `exec` holds a copy of every descriptor,
/// the ring's too, so the ring outlives the runtime's `close`. Here a duplicate
/// of the descriptor stands in for the child.
#[test]
fn a_ring_held_open_writes_into_no_dropped_buffer() {
    const LEN: usize = 512;
    // Leaked, so that a late write lands in memory the test can still read.
    let buffer: &'static mut [u8] = Box::leak(vec![0; LEN].into_boxed_slice());
    let watched = buffer.as_ptr();

    let runtime = Runtime::new().unwrap();
    // SAFETY: the runtime's descriptor is open while `runtime` lives.
    let held = unsafe { BorrowedFd::borrow_raw(runtime.as_raw_fd()) }
        .try_clone_to_owned()
        .unwrap();
    let address = runtime.block_on(async {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let address = socket.local_addr().unwrap();
        compio_runtime::spawn(async move {
            let _ = socket.recv_from(buffer).await;
        })
        .detach();
        compio_runtime::time::sleep(Duration::from_millis(10)).await;
        address
    });
    drop(runtime);

    let sender = StdUdpSocket::bind("127.0.0.1:0").unwrap();
    sender.send_to(&[0xAB; LEN], address).unwrap();
    thread::sleep(Duration::from_millis(10));
    drop(held);

    // SAFETY: the allocation is leaked; the receive that borrowed it is gone.
    let after = unsafe { std::slice::from_raw_parts(watched, LEN) };
    assert!(
        after.iter().all(|&byte| byte == 0),
        "the kernel wrote into the buffer of a dropped runtime's receive"
    );
}

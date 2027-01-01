//! What a program wrote, on its way from the thread that reads it to the
//! one that shows it. The pieces are collected: many small ones cost no
//! more than one. A program that writes faster than it is shown waits,
//! instead of filling the memory.

use crate::pty::Pty;
use std::collections::VecDeque;
use std::io::Read;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Bytes that may wait.
const FULL: usize = 256 * 1024;
/// How long the output of a program that has ended in its terminal is
/// waited for: one it left behind may keep the terminal open.
const LAST_WORDS: Duration = Duration::from_millis(500);

#[derive(Default)]
struct Waiting {
    bytes: VecDeque<u8>,
    /// Nobody takes them any more.
    closed: bool,
}

#[derive(Default)]
struct Queue {
    waiting: Mutex<Waiting>,
    taken: Condvar,
}

/// What became of bytes that were sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    /// Nothing else was waiting: the receiver does not know of them yet.
    First,
    More,
    /// There is no receiver any more.
    Nowhere,
}

pub struct ByteSender(Arc<Queue>);

/// The end that takes the bytes; without it the sender is told so.
pub struct ByteReceiver(Arc<Queue>);

/// A queue of bytes between two threads.
pub fn byte_queue() -> (ByteSender, ByteReceiver) {
    let queue = Arc::new(Queue::default());
    (ByteSender(queue.clone()), ByteReceiver(queue))
}

impl ByteSender {
    /// Adds bytes behind the others, once there is room for them.
    pub fn send(&self, bytes: &[u8]) -> Sent {
        let waiting = self.0.waiting.lock();
        let room = waiting.and_then(|waiting| self.0.taken.wait_while(waiting, |waiting| waiting.bytes.len() >= FULL && !waiting.closed));
        let Some(mut waiting) = room.ok().filter(|waiting| !waiting.closed) else {
            return Sent::Nowhere;
        };
        let first = waiting.bytes.is_empty();
        waiting.bytes.extend(bytes);

        if first {
            Sent::First
        } else {
            Sent::More
        }
    }
}

impl ByteReceiver {
    /// Takes the next bytes, at most `most`; none when nothing waits.
    pub fn take(&self, most: usize) -> Vec<u8> {
        let Ok(mut waiting) = self.0.waiting.lock() else {
            return Vec::new();
        };
        let count = waiting.bytes.len().min(most);
        let bytes = waiting.bytes.drain(..count).collect();
        self.0.taken.notify_all();
        bytes
    }
}

impl Drop for ByteReceiver {
    fn drop(&mut self) {
        if let Ok(mut waiting) = self.0.waiting.lock() {
            waiting.closed = true;
        }

        self.0.taken.notify_all();
    }
}

/// Sends what `reader` gives until it ends, or nobody takes it any more.
/// `tell` is called whenever the receiver has to be told of new bytes.
pub fn read_to_queue(mut reader: impl Read, queue: &ByteSender, tell: impl Fn()) {
    let mut buffer = [0u8; 8192];

    while let Ok(count) = reader.read(&mut buffer) {
        if count == 0 {
            break;
        }

        match queue.send(&buffer[..count]) {
            Sent::First => tell(),
            Sent::More => {}
            Sent::Nowhere => break,
        }
    }
}

/// Waits until the program of a terminal has ended and what it wrote was
/// read: the sender of `read` is dropped then. Returns the exit code.
pub fn wait_heard(pty: &dyn Pty, read: &Receiver<()>) -> Option<i32> {
    let code = pty.wait();
    let _ = read.recv_timeout(LAST_WORDS);
    code
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn pieces_are_collected_and_told_of_once() {
        let (sender, receiver) = byte_queue();
        let told = AtomicUsize::new(0);
        read_to_queue((&b"Number: "[..]).chain(&b"7"[..]).chain(&b"\n"[..]), &sender, || {
            let _ = told.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!((told.load(Ordering::SeqCst), receiver.take(6), receiver.take(100), receiver.take(100)), (1, b"Number".to_vec(), b": 7\n".to_vec(), vec![]));
        assert_eq!((sender.send(b"a"), sender.send(b"b")), (Sent::First, Sent::More));
    }

    #[test]
    fn a_writer_waits_while_the_queue_is_full_and_ends_with_the_receiver() {
        let (sender, receiver) = byte_queue();
        let writer = std::thread::spawn(move || {
            let sent: Vec<Sent> = (0..3).map(|_| sender.send(&vec![1; FULL])).collect();
            sent
        });
        let mut taken = 0;

        while taken < FULL * 2 {
            let bytes = receiver.take(FULL).len();
            assert!(bytes <= FULL);
            taken += bytes;
        }

        drop(receiver);
        let sent = writer.join().unwrap();
        assert_eq!(sent[0], Sent::First);
        assert!(sent[2] == Sent::Nowhere || sent[2] == Sent::First, "{sent:?}");
    }
}

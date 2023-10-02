use std::collections::VecDeque;
use std::io::Error;
use std::pin::Pin;
use std::slice::from_raw_parts;
use std::sync::Mutex;
use std::task::{Context, Poll, Waker};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use crate::{ReaderCallback, WriterCallback};

static BUFFER: Mutex<VecDeque<Vec<u8>>> = Mutex::new(VecDeque::new());

static WAKER: Mutex<Option<Waker>> = Mutex::new(None);


pub struct NePacketTunnelFlow {

    reader: ReaderCallback,

    writer: WriterCallback,
}

impl NePacketTunnelFlow {

    pub fn new(reader: ReaderCallback, writer: WriterCallback) -> NePacketTunnelFlow {
        NePacketTunnelFlow {
            reader,
            writer,
        }
    }

    pub unsafe fn receive(packets: *const *const u8, lens: *const usize, len: usize) {
        match BUFFER.lock() {
            Ok(mut data) => {
                for i in 0..len {
                    let packet = *packets.offset(i as isize);
                    let len = *lens.offset(i as isize);
                    let slice = from_raw_parts(packet, len);

                    data.push_back(slice.to_vec());
                }
            }
            Err(_) => {
                // Ignore?
            }
        }

        match WAKER.lock() {
            Ok(mut waker) => {
                if waker.is_some() {
                    waker.take().unwrap().wake();
                }
            }
            Err(_) => {
                // Well. At least, *when* Onionmasq wants to read again, there's going to be data available.
            }
        }
    }
}

// getting the IP version number is super easy
// just do packet[0] >> 4 :p
// https://usercontent.irccloud-cdn.com/file/gEEMtxsn/image.png

// re async, I suspect what you might need to do is: grab the `Waker` from the async `Context` provided in `poll_read()`,
// send that to the Swift side somehow, and then in your completion handler, figure out a way to get the packet buffer(s) back to the Rust side,
// and call `Waker::wake()` in order to cause another poll_read call


// the way Rust's async works is: when asked to do something blocking, you can either do it right away, or you'd have to block to do it (so you can't)
// if you can do it right away, you do it, and you return Poll::Ready with the result
// if you can't do it right away, because you need to block, you get given something called a `Waker`, which you can use to wake up the task again
// so you can (for example) in another thread, wait on the thing in a blocking way, and then when the wait completes, use the waker to wake up the async task
// and then the async task will get polled again, see that it can now do the thing, and do the thing


impl AsyncRead for NePacketTunnelFlow {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let packet = match BUFFER.lock() {
            Ok(mut guard) => {
                guard.pop_front()
            }
            Err(_) => {
                None
            }
        };

        return match packet {
            Some(packet) => {
                buf.put_slice(&*packet);

                Poll::Ready(Ok(()))
            }
            None => {
                match WAKER.lock() {
                    Ok(mut waker) => {
                        *waker = Some(cx.waker().clone());
                    }
                    Err(_) => {
                        // Hmm. Well. Let's try to read anyway.
                    }
                }

                (self.reader)();

                Poll::Pending
            }
        }
    }
}

impl AsyncWrite for NePacketTunnelFlow {
    fn poll_write(self: Pin<&mut Self>, _cx: &mut Context<'_>, buf: &[u8]) -> Poll<Result<usize, Error>> {
        if (self.writer)(buf.as_ptr(), buf.len()) {
            Poll::Ready(Ok(buf.len()))
        }
        else {
            // TODO: How the hell do I return a proper error here?
            Poll::Ready(Ok(0))
        }
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Result<(), Error>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Result<(), Error>> {
        Poll::Ready(Ok(()))
    }
}

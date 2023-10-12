use crate::{ReaderCallback, WriterCallback};
use std::collections::VecDeque;
use std::io::{Error, ErrorKind};
use std::pin::Pin;
use std::slice::from_raw_parts;
use std::sync::Mutex;
use std::task::{Context, Poll, Waker};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

static BUFFER: Mutex<VecDeque<Vec<u8>>> = Mutex::new(VecDeque::new());

static WAKER: Mutex<Option<Waker>> = Mutex::new(None);

pub struct NePacketTunnelFlow {
    reader: ReaderCallback,

    writer: WriterCallback,
}

impl NePacketTunnelFlow {
    pub fn new(reader: ReaderCallback, writer: WriterCallback) -> NePacketTunnelFlow {
        NePacketTunnelFlow { reader, writer }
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

impl AsyncRead for NePacketTunnelFlow {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let packet = match BUFFER.lock() {
            Ok(mut guard) => guard.pop_front(),
            Err(_) => None,
        };

        return match packet {
            Some(packet) => {
                buf.put_slice(packet.as_slice());

                Poll::Ready(Ok(()))
            }
            None => {
                // Force unwrap here. If an error should happen, everything is already FUBAR'd anyway.
                let mut guard = WAKER.lock().unwrap();

                // Check, if we're already waiting for a read to complete.
                let already_reading = guard.is_some();

                // Replace the waker with the new one in any case.
                *guard = Some(cx.waker().clone());

                if !already_reading {
                    (self.reader)();
                }

                Poll::Pending
            }
        };
    }
}

impl AsyncWrite for NePacketTunnelFlow {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<Result<usize, Error>> {
        if (self.writer)(buf.as_ptr(), buf.len()) {
            Poll::Ready(Ok(buf.len()))
        } else {
            Poll::Ready(Err(Error::new(
                ErrorKind::Other,
                "Couldn't write to the NEPacketTunnelFlow",
            )))
        }
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Result<(), Error>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Result<(), Error>> {
        Poll::Ready(Ok(()))
    }
}

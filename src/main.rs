use anyhow::{anyhow, Result};
use bbqueue::framed::{FrameConsumer, FrameGrantR, FrameGrantW, FrameProducer};
use bbqueue::{BBBuffer, Consumer, Producer};
use futures::future::Either;
use futures::StreamExt;
use smoltcp::iface::InterfaceBuilder;
use smoltcp::phy;
use smoltcp::phy::{DeviceCapabilities, Medium};
use smoltcp::socket::TcpSocket;
use smoltcp::storage::RingBuffer;
use smoltcp::time::Instant;
use smoltcp::wire::{IpAddress, IpCidr};
use std::io;
use std::io::{Error, ErrorKind};
use std::ops::DerefMut;
use std::os::unix::prelude::AsRawFd;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::sync::{Notify, Semaphore};
use tokio_tun::TunBuilder;
use tokio_util::sync::PollSemaphore;

const DEVICE_BUFFER_SIZE: usize = 3000;
const DEVICE_READ_SIZE: usize = 1000;
const QUEUE_SIZE: usize = 3000;

struct Notifier {
    inner: PollSemaphore,
}

impl Notifier {
    /// Take all available permits from the semaphore, and return `true` if there were any.
    /// Return an I/O error if the semaphore is closed.
    ///
    /// After running this, other things holding the semaphore will wake up the current task
    /// if they add any permits to it.
    fn exhaust_permits(&mut self, cx: &mut Context<'_>) -> io::Result<bool> {
        let mut got_permits = false;
        loop {
            match self.inner.poll_acquire(cx) {
                // Got a permit! Retry the loop to see if there are any more.
                Poll::Ready(Some(permit)) => {
                    got_permits = true;
                    permit.forget();
                }
                // The semaphore was closed; error out.
                Poll::Ready(None) => {
                    return Err(io::Error::new(
                        io::ErrorKind::Other,
                        "Notifier semaphore closed",
                    ))
                }
                // We've registered a wakeup, so we'll yield.
                Poll::Pending => break,
            }
        }
        Ok(got_permits)
    }
}

struct PollableAsyncDevice<T> {
    // FIXME(eta): this is far from ideal but I am fed up with pinning and just want it to work
    inner: Pin<Box<T>>,
    rx_buffer: FrameProducer<'static, QUEUE_SIZE>,
    rx_notifier: Notifier,
    tx_buffer: FrameConsumer<'static, QUEUE_SIZE>,
    tx_notifier: Notifier,
    mtu: usize,
    broken: bool,
}

impl<T> futures::Stream for PollableAsyncDevice<T>
where
    T: AsyncRead + AsyncWrite,
{
    type Item = Result<(), io::Error>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        eprintln!("* polled");
        let this = self.get_mut();
        // We set this flag if we did something this poll round. This is used to notify
        // the calling code that it should prod the smoltcp stack.
        let mut did_something = false;

        // Copy packets from the transmit buffer into `inner`.
        // (But don't bother if nobody's touched our semaphore to say there are packets.)
        if this.tx_notifier.exhaust_permits(cx)? {
            eprintln!("* attempting a transmit");
            while let Some(pkt) = this.tx_buffer.read() {
                match this.inner.as_mut().poll_write(cx, &*pkt) {
                    Poll::Ready(Ok(n)) => {
                        if n != pkt.len() {
                            // That's not supposed to happen: we assume our underlying writer won't
                            // try to split packet writes!
                            this.broken = true;
                            return Poll::Ready(Some(Err(io::Error::new(io::ErrorKind::Other, format!("PollableAsyncDevice's writer wrote only {} bytes of a {} packet in one go", n, pkt.len())))));
                        }
                        // We wrote a packet. Release it to mark it done, and loop to get another.
                        pkt.release();
                        eprintln!("→ transmitted a packet of len {}", n);
                        did_something = true;
                    }
                    Poll::Ready(Err(e)) => {
                        // Encountered an I/O error!
                        this.broken = true;
                        return Poll::Ready(Some(Err(e)));
                    }
                    Poll::Pending => {
                        // Not ready to write yet. That's fine; don't release the packet, and break
                        // out, since we aren't going to be able to write any more.
                        break;
                    }
                }
            }
        }

        // Move bytes from `inner` into the receive buffer, by trying to reserve a spot in the
        // buffer, and then doing a read.
        // If the reservation fails, we pull permits from the semaphore and retry until we either
        // succeed in getting a slot, or hit pending.
        this.rx_notifier.exhaust_permits(cx)?;
        if let Ok(mut grant) = this.rx_buffer.grant(this.mtu) {
            eprintln!("* attempting a read");
            assert_eq!(grant.len(), this.mtu);
            let mut readbuf = ReadBuf::new(&mut *grant);
            match this.inner.as_mut().poll_read(cx, &mut readbuf) {
                Poll::Ready(Ok(())) => {
                    let n_filled = readbuf.filled().len();
                    grant.commit(n_filled);
                    eprintln!("→ received a packet of len {}", n_filled);
                    did_something = true;
                }
                Poll::Ready(Err(e)) => {
                    // Encountered an I/O error!
                    this.broken = true;
                    return Poll::Ready(Some(Err(e)));
                }
                Poll::Pending => {}
            }
        }

        if did_something {
            // You'd think this is Lisp with the amount of parens!
            Poll::Ready(Some(Ok(())))
        } else {
            Poll::Pending
        }
    }
}

struct AsyncDevice {
    tx_buffer: FrameProducer<'static, QUEUE_SIZE>,
    tx_sem: Arc<Semaphore>,
    rx_buffer: FrameConsumer<'static, QUEUE_SIZE>,
    rx_sem: Arc<Semaphore>,
    medium: Medium,
    mtu: usize,
}

impl AsyncDevice {
    pub fn new<T: AsyncRead + AsyncWrite>(
        rw: T,
        medium: Medium,
        mtu: usize,
    ) -> (Self, PollableAsyncDevice<T>) {
        // FIXME FIXME FIXME
        let txb = Box::leak(Box::new(BBBuffer::new()));
        let rxb = Box::leak(Box::new(BBBuffer::new()));
        let (txb_p, txb_c) = txb.try_split_framed().unwrap();
        let (rxb_p, rxb_c) = rxb.try_split_framed().unwrap();
        let tx_sem = Arc::new(Semaphore::new(0));
        let rx_sem = Arc::new(Semaphore::new(0));
        (
            Self {
                tx_buffer: txb_p,
                tx_sem: Arc::clone(&tx_sem),
                rx_buffer: rxb_c,
                rx_sem: Arc::clone(&rx_sem),
                medium,
                mtu,
            },
            PollableAsyncDevice {
                inner: Box::pin(rw),
                rx_buffer: rxb_p,
                rx_notifier: Notifier {
                    inner: PollSemaphore::new(rx_sem),
                },
                tx_buffer: txb_c,
                tx_notifier: Notifier {
                    inner: PollSemaphore::new(tx_sem),
                },
                mtu,
                broken: false,
            },
        )
    }
}

struct AsyncDeviceRxToken<'a> {
    grant: FrameGrantR<'a, QUEUE_SIZE>,
    sem: &'a Semaphore,
}

impl<'a> phy::RxToken for AsyncDeviceRxToken<'a> {
    fn consume<R, F>(mut self, _: Instant, f: F) -> smoltcp::Result<R>
    where
        F: FnOnce(&mut [u8]) -> smoltcp::Result<R>,
    {
        eprintln!("= RxToken::consume()");
        let ret = f(&mut *self.grant);
        self.grant.release();
        self.sem.add_permits(1);
        eprintln!("+ added one rx permit, ret = {:?}", ret.as_ref().err());
        ret
    }
}

struct AsyncDeviceTxToken<'a> {
    grant: FrameGrantW<'a, QUEUE_SIZE>,
    sem: &'a Semaphore,
}

impl<'a> phy::TxToken for AsyncDeviceTxToken<'a> {
    fn consume<R, F>(mut self, _: Instant, len: usize, f: F) -> smoltcp::Result<R>
    where
        F: FnOnce(&mut [u8]) -> smoltcp::Result<R>,
    {
        eprintln!("= TxToken::consume()");
        // note: smoltcp expects the buffer to be sized *exactly*
        let ret = f(&mut self.grant[..len]);
        self.grant.commit(len);
        self.sem.add_permits(1);
        eprintln!("+ added one tx permit, ret = {:?}", ret.as_ref().err());
        ret
    }
}

impl<'a> phy::Device<'a> for AsyncDevice {
    type RxToken = AsyncDeviceRxToken<'a>;
    type TxToken = AsyncDeviceTxToken<'a>;

    fn receive(&'a mut self) -> Option<(Self::RxToken, Self::TxToken)> {
        if let Some(rx_grant) = self.rx_buffer.read() {
            if let Ok(tx_grant) = self.tx_buffer.grant(self.mtu) {
                return Some((
                    AsyncDeviceRxToken {
                        grant: rx_grant,
                        sem: &self.rx_sem,
                    },
                    AsyncDeviceTxToken {
                        grant: tx_grant,
                        sem: &self.tx_sem,
                    },
                ));
            }
        }
        None
    }

    fn transmit(&'a mut self) -> Option<Self::TxToken> {
        eprintln!("= transmit()");
        if let Ok(grant) = self.tx_buffer.grant(self.mtu) {
            Some(AsyncDeviceTxToken {
                grant,
                sem: &self.tx_sem,
            })
        } else {
            None
        }
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut capabs = DeviceCapabilities::default();
        capabs.max_transmission_unit = self.mtu;
        capabs.medium = self.medium;
        capabs
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let tun = TunBuilder::new()
        .name("test0")
        .tap(false)
        .packet_info(false)
        .up()
        .try_build()
        .map_err(|e| anyhow!("failed to create tun: {}", e))?;

    println!("tun created, name: {}, fd: {}", tun.name(), tun.as_raw_fd());

    let (dev, mut poll_dev) = AsyncDevice::new(tun, Medium::Ip, 1500);

    let mut iface = InterfaceBuilder::new(dev, vec![])
        .ip_addrs(vec![IpCidr::new(IpAddress::v4(10, 0, 0, 1), 24)])
        .finalize();

    let socket = TcpSocket::new(
        RingBuffer::new(vec![0; 2000]),
        RingBuffer::new(vec![0; 2000]),
    );

    let handle = iface.add_socket(socket);
    {
        let (socket, ctxt) = iface.get_socket_and_context::<TcpSocket>(handle);

        socket
            .connect(
                ctxt,
                (IpAddress::v4(10, 0, 0, 2), 3000),
                (IpAddress::v4(10, 0, 0, 1), 65000),
            )
            .expect("socket connect");
    }
    loop {
        let now = Instant::now();
        eprintln!("iface poll:");
        eprint!(
            "iface poll result {:?}, delay {:?}",
            iface.poll(now),
            iface.poll_delay(now)
        );
        let poll_delay = iface
            .poll_delay(now)
            .map(|x| Either::Left(tokio::time::sleep(std::time::Duration::from(x))))
            .unwrap_or_else(|| Either::Right(futures::future::pending::<()>()));
        tokio::select! {
            _ = poll_delay => {
                eprintln!("poll delay elapsed, repolling");
            }
            res = poll_dev.next() => {
                res.expect("asyncdevice error");
                eprintln!("asyncdevice did something");
            }
        }
        let socket = iface.get_socket::<TcpSocket>(handle);
        eprintln!(
            "socket state: {:?}, can send: {:?}, can recv: {:?}",
            socket.state(),
            socket.can_send(),
            socket.can_recv()
        );
        if socket.can_recv() && socket.can_send() {
            let mut buf = vec![];
            socket
                .recv(|slice| {
                    buf.extend_from_slice(slice);
                    (slice.len(), ())
                })
                .expect("socket recv");
            let n = socket.send_slice(&buf).expect("socket send");
            eprintln!("echoed {}/{} bytes", n, buf.len());
        }
    }
    Ok(())
}

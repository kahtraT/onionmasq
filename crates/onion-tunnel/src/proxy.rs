use crate::accounting::BandwidthCounter;
use arti_client::config::BoolOrAuto;
use arti_client::TorClient;
use arti_client::{CountryCode, TorAddr};
use arti_client::{DangerouslyIntoTorAddr, StreamPrefs};
use smoltcp::wire::{IpAddress, IpEndpoint};
use std::future::Future;
use std::io;
use std::io::{Error, ErrorKind};
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tracing::trace;

use crate::dns::LockedDnsCookies;
use crate::isolation::OnionIsolationKey;
use crate::runtime::OnionTunnelArtiRuntime;
use crate::scaffolding::{ConnectionDetails, FailedConnectionDetails};
use crate::socket::TcpSocket;
use crate::TunnelScaffolding;

// TODO(eta): This is probably very overengineered, and might be better off getting removed...
struct InteractiveCopier<R, W> {
    reader: R,
    writer: W,
    buffer: [u8; 1024],
    start: usize,
    end: usize,
    flushing: bool,
    is_tx: bool,
    counter: Option<Arc<BandwidthCounter>>,
}

impl<R, W> InteractiveCopier<R, W>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    fn new(reader: R, writer: W, is_tx: bool, counter: Option<Arc<BandwidthCounter>>) -> Self {
        Self {
            reader,
            writer,
            buffer: [0; 1024],
            start: 0,
            end: 0,
            flushing: false,
            is_tx,
            counter,
        }
    }
}

impl<R, W> Future for InteractiveCopier<R, W>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    type Output = io::Result<()>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = Pin::into_inner(self);
        loop {
            if this.flushing {
                // When the writer's finished flushing, we're done too (reader got closed).
                return Pin::new(&mut this.writer).poll_flush(cx);
            }
            // First, check if we have any data to write out.
            if this.end != 0 {
                let bytes_to_write = this.end - this.start;
                assert_ne!(bytes_to_write, 0);

                match Pin::new(&mut this.writer).poll_write(cx, &this.buffer[this.start..this.end])
                {
                    // Writer closed.
                    Poll::Ready(Ok(0)) => return Poll::Ready(Ok(())),
                    Poll::Ready(Ok(v)) => {
                        if let Some(ref counter) = this.counter {
                            if this.is_tx {
                                counter.on_tx(v as u64);
                            } else {
                                counter.on_rx(v as u64);
                            }
                        }
                        if v == bytes_to_write {
                            // We've written the whole buffer, so clear it out.
                            this.end = 0;
                            this.start = 0;
                        } else {
                            // Advance the start pointer to the start of the bit
                            // we haven't written yet, and try to write that bit.
                            this.start += v;
                            continue;
                        }
                    }
                    Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                    Poll::Pending => return Poll::Pending,
                }
            }
            // Once we've written everything out, try and read.
            let mut read_buf = ReadBuf::new(&mut this.buffer);
            match Pin::new(&mut this.reader).poll_read(cx, &mut read_buf) {
                Poll::Ready(Ok(())) => {
                    let bytes_read = read_buf.filled().len();
                    if bytes_read == 0 {
                        // Reader's closed, so just flush out all the written data.
                        this.flushing = true;
                        continue;
                    }
                    this.end = bytes_read;
                    continue;
                }
                Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                Poll::Pending => {
                    // Nothing to read, so let's flush.
                    if let Poll::Ready(Err(e)) = Pin::new(&mut this.writer).poll_flush(cx) {
                        return Poll::Ready(Err(e));
                    }
                    return Poll::Pending;
                }
            }
        }
    }
}

pub(crate) struct ArtiProxy<S: TunnelScaffolding> {
    socket: TcpSocket,
    arti: TorClient<OnionTunnelArtiRuntime<S>>,
    cookies: LockedDnsCookies,
    isolation_key: OnionIsolationKey,
    country_code: Option<CountryCode>,
    scaffolding: Arc<S>,
    source: IpEndpoint,
    dest: IpEndpoint,
}

impl<S> ArtiProxy<S>
where
    S: TunnelScaffolding,
{
    pub(crate) fn new(
        socket: TcpSocket,
        arti: TorClient<OnionTunnelArtiRuntime<S>>,
        cookies: LockedDnsCookies,
        isolation_key: OnionIsolationKey,
        country_code: Option<CountryCode>,
        scaffolding: Arc<S>,
        source: IpEndpoint,
        dest: IpEndpoint,
    ) -> Self {
        Self {
            socket,
            arti,
            cookies,
            isolation_key,
            country_code,
            scaffolding,
            source,
            dest,
        }
    }

    pub async fn start(&mut self) -> io::Result<()> {
        let dest = self.dest;
        let tor_addr = {
            #[allow(clippy::unwrap_used)]
            let cookies = self.cookies.lock().unwrap();
            if let Some(hostname) = cookies.get(Some(self.isolation_key.app_id), &dest.addr) {
                TorAddr::from((hostname, dest.port))
            } else if let Some(hostname) = cookies.get(None, &dest.addr) {
                // Check if there are any fallback DNS entries.
                trace!("Warning: using fallback isolation key for {}", dest.addr);
                TorAddr::from((hostname, dest.port))
            } else {
                // FIXME(eta): This should reset the connection if we *should* have a cookie, but don't.
                let ip_addr: IpAddr = dest.addr.into();
                (ip_addr, dest.port).into_tor_addr_dangerously()
            }
        };

        let tor_addr = match tor_addr {
            Ok(v) => v,
            Err(e) => {
                return Err(Error::new(
                    ErrorKind::Other,
                    format!("failed to resolve {dest:?} into a TorAddr: {e:?}"),
                ));
            }
        };

        trace!("Initiating Arti connection to {:?}", tor_addr);

        let mut stream_prefs = StreamPrefs::new();

        // Make the connection prefer the appropriate address family for the kind of address we were
        // given.
        // FIXME(eta): It would be great to make this ipv6_only() etc. However:
        //             - Arti doesn't actually seem to honour this yet(?)
        //             - This will break Happy Eyeballs horrifically since the connection will
        //               succeed and then get instantly reset
        match dest.addr {
            IpAddress::Ipv4(_) => {
                stream_prefs.ipv4_preferred();
            }
            IpAddress::Ipv6(_) => {
                stream_prefs.ipv6_preferred();
            }
        }

        // Isolate with our homegrown isolation token.
        stream_prefs.set_isolation(self.isolation_key);

        // Restrict the country code if we were asked to.
        if let Some(cc) = self.country_code {
            stream_prefs.exit_country(cc);
        }

        stream_prefs.connect_to_onion_services(BoolOrAuto::Explicit(true));

        let arti_stream = match self
            .arti
            .connect_with_prefs(tor_addr.clone(), &stream_prefs)
            .await
        {
            Ok(v) => v,
            Err(e) => {
                self.scaffolding.on_arti_failure(FailedConnectionDetails {
                    proxy_src: self.source,
                    proxy_dst: self.dest,
                    tor_dst: tor_addr.clone(),
                    isolation_key: self.isolation_key.app_id,
                    error: e.clone(),
                });
                return Err(Error::new(
                    ErrorKind::Other,
                    format!("failed to connect to {tor_addr:?} via Arti: {e}"),
                ));
            }
        };

        trace!("Got Arti stream for {:?}", tor_addr);
        self.scaffolding.on_established(ConnectionDetails {
            proxy_src: self.source,
            proxy_dst: self.dest,
            tor_dst: &tor_addr,
            isolation_key: self.isolation_key.app_id,
            tor_circuit: arti_stream.circuit(),
        });

        let (arti_r, arti_w) = arti_stream.split();
        let counter = self
            .scaffolding
            .get_bandwidth_counter(self.isolation_key.app_id);
        let arti_to_tun =
            InteractiveCopier::new(arti_r, self.socket.clone(), false, counter.clone());
        let tun_to_arti = InteractiveCopier::new(self.socket.clone(), arti_w, true, counter);

        loop {
            tokio::select! {
                result = arti_to_tun => break result,
                result = tun_to_arti => break result,
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod test {
    use crate::accounting::BandwidthCounter;
    use crate::proxy::InteractiveCopier;
    use rand::prelude::*;
    use std::cmp;
    use std::io::Error;
    use std::pin::Pin;
    use std::sync::Arc;
    use std::task::{Context, Poll};
    use tokio::io::AsyncWrite;

    /// A writer that only writes up to `bound` bytes every poll_write() call.
    ///
    /// In addition, we'll keep track of the total number of bytes written and panic if it
    /// exceeds `total_expected`. (This is to prevent the copier from writing indefinitely.)
    ///
    /// This exists to catch bugs in `InteractiveCopier`.
    struct BoundedWriter<T> {
        bound: usize,
        total_written: usize,
        total_expected: usize,
        inner: T,
    }

    impl<T: AsyncWrite + Unpin> AsyncWrite for BoundedWriter<T> {
        fn poll_write(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &[u8],
        ) -> Poll<Result<usize, Error>> {
            let end = cmp::min(buf.len(), self.bound);
            match Pin::new(&mut self.inner).poll_write(cx, &buf[0..end]) {
                Poll::Ready(Ok(v)) => {
                    self.total_written += v;
                    if self.total_written > self.total_expected {
                        panic!("wrote too much!");
                    }
                    Poll::Ready(Ok(v))
                }
                x => x,
            }
        }

        fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), Error>> {
            Pin::new(&mut self.inner).poll_flush(cx)
        }

        fn poll_shutdown(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
        ) -> Poll<Result<(), Error>> {
            Pin::new(&mut self.inner).poll_shutdown(cx)
        }
    }

    #[tokio::test]
    async fn interactive_copier_basic() {
        let mut data = vec![0u8; 4096];
        let mut out = vec![];

        thread_rng().fill_bytes(&mut data);

        InteractiveCopier::new(&data as &[u8], &mut out, false, None)
            .await
            .unwrap();

        assert_eq!(data, out);
    }

    #[tokio::test]
    async fn interactive_copier_counter() {
        let mut data = vec![0u8; 4096];
        let mut out = vec![];

        thread_rng().fill_bytes(&mut data);

        let counter = Arc::new(BandwidthCounter::new());

        InteractiveCopier::new(&data as &[u8], &mut out, false, Some(Arc::clone(&counter)))
            .await
            .unwrap();

        assert_eq!(data, out);
        assert_eq!(counter.bytes_rx(), 4096);
        assert_eq!(counter.bytes_tx(), 0);
    }

    #[tokio::test]
    async fn interactive_copier_bounded() {
        let mut data = vec![0u8; 2048];
        let mut out = vec![];
        let mut writer = BoundedWriter {
            bound: 500,
            total_written: 0,
            total_expected: 2048,
            inner: &mut out,
        };

        thread_rng().fill_bytes(&mut data);

        InteractiveCopier::new(&data as &[u8], &mut writer, false, None)
            .await
            .unwrap();

        assert_eq!(data, out);
    }
}

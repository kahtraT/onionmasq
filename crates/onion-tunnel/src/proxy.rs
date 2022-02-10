use log::info;
use tokio::io::AsyncReadExt;

use crate::socket::TcpSocket;

pub struct ArtiProxy {
    socket: TcpSocket,
}

impl ArtiProxy {
    pub fn new(socket: TcpSocket) -> Self {
        Self { socket }
    }

    pub async fn start(&mut self) {
        info!("Starting Arti Proxy");

        loop {
            let mut buffer = [0;4096];

            info!("Reading on socket...");
            tokio::select! {
                r = self.socket.read(&mut buffer[..]) => match r {
                    Ok(_) => info!("{:?}", buffer),
                    Err(_) => break,
                }
            };
        }
    }
}

#![allow(clippy::disallowed_methods)]

use std::io;

use example_veldra_inbound_adapter::bootstrap::co_lo::trade::sbe::frame::{
    encode_frame, validate_frame_len,
};
use example_veldra_inbound_adapter::bootstrap::co_lo::trade::sbe::{
    encode_error_response, encode_outcome, handle_sbe_request,
};
use monoio::io::{AsyncReadRentExt, AsyncWriteRentExt};
use monoio::net::{TcpListener, TcpStream};

#[monoio::main]
async fn main() -> io::Result<()> {
    let bind_address =
        std::env::var("CO_LO_TRADE_ADDR").unwrap_or_else(|_| "127.0.0.1:9090".to_owned());
    let listener = TcpListener::bind(bind_address)?;
    loop {
        let (stream, _) = listener.accept().await?;
        monoio::spawn(async move {
            let _result = serve_connection(stream).await;
        });
    }
}

async fn serve_connection(mut stream: TcpStream) -> io::Result<()> {
    loop {
        let (length_result, length_bytes) = stream.read_exact(Box::new([0_u8; 4])).await;
        length_result?;
        let frame_len = usize::try_from(u32::from_le_bytes(*length_bytes))
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "frame length overflow"))?;
        validate_frame_len(frame_len)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;

        let (frame_result, frame) = stream.read_exact(vec![0_u8; frame_len]).await;
        frame_result?;
        let request_id_bytes = frame
            .get(..8)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing request id"))?;
        let request_id = u64::from_le_bytes(
            request_id_bytes
                .try_into()
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid request id"))?,
        );
        let payload = frame
            .get(8..)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing SBE payload"))?;

        let response_payload = match handle_sbe_request(payload) {
            Ok(outcome) => encode_outcome(&outcome)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?,
            Err(error) => encode_error_response(&error),
        };
        let response_frame = encode_frame(request_id, &response_payload)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let (write_result, _) = stream.write_all(response_frame).await;
        write_result?;
    }
}

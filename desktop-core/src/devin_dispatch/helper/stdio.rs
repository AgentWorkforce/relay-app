//! Native pipes registered with the reactor. Dropping a pending read never
//! leaves a blocking stdin task holding the runtime's shutdown open.
use rustix::{
    fd::OwnedFd,
    fs::{fcntl_getfl, fcntl_setfl, OFlags},
};
use std::{
    io,
    pin::Pin,
    task::{ready, Context, Poll},
};
use tokio::{
    io::unix::AsyncFd,
    io::{AsyncRead, AsyncWrite, ReadBuf},
};

struct Descriptor {
    fd: OwnedFd,
    flags: OFlags,
}
impl std::os::fd::AsRawFd for Descriptor {
    fn as_raw_fd(&self) -> std::os::fd::RawFd {
        self.fd.as_raw_fd()
    }
}
impl Drop for Descriptor {
    fn drop(&mut self) {
        let _ = fcntl_setfl(&self.fd, self.flags);
    }
}
pub(super) struct Pipe(AsyncFd<Descriptor>);
impl Pipe {
    fn new(fd: OwnedFd) -> io::Result<Self> {
        let flags = fcntl_getfl(&fd)?;
        fcntl_setfl(&fd, flags | OFlags::NONBLOCK)?;
        Ok(Self(AsyncFd::new(Descriptor { fd, flags })?))
    }
    pub(super) fn stdin() -> io::Result<Self> {
        Self::new(rustix::io::dup(rustix::stdio::stdin())?)
    }
    pub(super) fn stdout() -> io::Result<Self> {
        Self::new(rustix::io::dup(rustix::stdio::stdout())?)
    }
}
impl AsyncRead for Pipe {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if buffer.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        loop {
            let mut ready = ready!(self.0.poll_read_ready(cx))?;
            match ready.try_io(|inner| {
                rustix::io::read(&inner.get_ref().fd, buffer.initialize_unfilled())
                    .map_err(io::Error::from)
            }) {
                Ok(Ok(count)) => {
                    buffer.advance(count);
                    return Poll::Ready(Ok(()));
                }
                Ok(Err(error)) if error.kind() == io::ErrorKind::Interrupted => continue,
                Ok(Err(error)) => return Poll::Ready(Err(error)),
                Err(_) => continue,
            }
        }
    }
}
impl AsyncWrite for Pipe {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        loop {
            let mut ready = ready!(self.0.poll_write_ready(cx))?;
            match ready.try_io(|inner| {
                rustix::io::write(&inner.get_ref().fd, bytes).map_err(io::Error::from)
            }) {
                Ok(Err(error)) if error.kind() == io::ErrorKind::Interrupted => continue,
                Ok(result) => return Poll::Ready(result),
                Err(_) => continue,
            }
        }
    }
    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    #[test]
    fn pending_native_read_cancels_and_runtime_shutdown_does_not_wait_for_eof() {
        let (reader, writer) = rustix::pipe::pipe().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let mut pipe = Pipe::new(reader).unwrap();
            let mut byte = [0];
            assert!(tokio::time::timeout(
                std::time::Duration::from_millis(20),
                pipe.read(&mut byte)
            )
            .await
            .is_err());
            // Keep the other endpoint open through runtime destruction.
        });
        let started = std::time::Instant::now();
        drop(runtime);
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        drop(writer);
    }
    #[tokio::test]
    async fn nonblocking_native_pipes_read_and_write_frames() {
        let (reader, writer) = rustix::pipe::pipe().unwrap();
        let mut reader = Pipe::new(reader).unwrap();
        let mut writer = Pipe::new(writer).unwrap();
        writer.write_all(b"frame\n").await.unwrap();
        let mut bytes = [0; 6];
        reader.read_exact(&mut bytes).await.unwrap();
        assert_eq!(&bytes, b"frame\n");
    }
}

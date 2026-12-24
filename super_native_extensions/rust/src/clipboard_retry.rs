use std::{cell::Cell, time::Duration};

use irondash_run_loop::RunLoop;

use crate::error::{NativeExtensionsError, NativeExtensionsResult};

const DELAYS_MS: [u64; 3] = [10, 20, 40];

pub(crate) async fn retry<T>(
    mut access: impl FnMut() -> NativeExtensionsResult<T>,
) -> NativeExtensionsResult<T> {
    for delay in DELAYS_MS {
        match access() {
            Err(NativeExtensionsError::ClipboardBusy(_)) => {
                // Stay on the OLE apartment thread without blocking its message pump.
                RunLoop::current().wait(Duration::from_millis(delay)).await;
            }
            result => return result,
        }
    }
    access()
}

pub(crate) async fn retry_write(
    mut write: impl FnMut() -> NativeExtensionsResult<()>,
) -> NativeExtensionsResult<()> {
    // A newer copy can arrive on the same run loop while an older one is waiting.
    thread_local! {
        static LAST_WRITE: Cell<usize> = const { Cell::new(0) };
    }
    let id = LAST_WRITE.get().wrapping_add(1);
    LAST_WRITE.set(id);
    retry(|| {
        if LAST_WRITE.get() != id {
            return Err(NativeExtensionsError::ClipboardWriteSuperseded);
        }
        write()
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::{future::Future, rc::Rc};

    use irondash_message_channel::{PlatformError, Value};

    use super::*;

    fn run<T: 'static>(future: impl Future<Output = T> + 'static) -> T {
        let result = Rc::new(Cell::new(None));
        let output = result.clone();
        let run_loop = RunLoop::current();
        run_loop.spawn(async move {
            output.set(Some(future.await));
            RunLoop::current().stop();
        });
        run_loop.run();
        result.take().unwrap()
    }

    fn busy() -> NativeExtensionsError {
        NativeExtensionsError::ClipboardBusy("0x800401D0".into())
    }

    #[test]
    fn recovers_from_contention() {
        let mut attempts = 0;
        let result = run(retry(move || {
            attempts += 1;
            if attempts < 3 {
                Err(busy())
            } else {
                Ok(attempts)
            }
        }));
        assert_eq!(result.unwrap(), 3);
    }

    #[test]
    fn reports_persistent_contention_and_does_not_retry_other_errors() {
        for (busy_clipboard, expected_attempts, detail) in
            [(true, 4, "clipboardBusy"), (false, 1, "otherError")]
        {
            let (attempts, result) = run(async move {
                let mut attempts = 0;
                let result = retry_write(|| {
                    attempts += 1;
                    Err(if busy_clipboard {
                        busy()
                    } else {
                        NativeExtensionsError::OtherError("failed".into())
                    })
                })
                .await;
                (attempts, result)
            });
            assert_eq!(attempts, expected_attempts);
            let error = PlatformError::from(result.unwrap_err());
            assert_eq!(error.detail, Value::from(detail));
        }
    }

    #[test]
    fn a_new_copy_supersedes_a_waiting_write() {
        let (attempts, result) = run(async {
            let mut attempts = 0;
            let result = retry_write(|| {
                attempts += 1;
                if attempts == 1 {
                    RunLoop::current().spawn(retry_write(|| Ok(())));
                    Err(busy())
                } else {
                    Ok(())
                }
            })
            .await;
            (attempts, result)
        });
        assert_eq!(attempts, 1);
        assert!(matches!(
            result,
            Err(NativeExtensionsError::ClipboardWriteSuperseded)
        ));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn only_cant_open_is_retryable() {
        use windows::{
            core::Error,
            Win32::Foundation::{CLIPBRD_E_CANT_OPEN, CLIPBRD_E_CANT_SET},
        };
        for (code, detail) in [
            (CLIPBRD_E_CANT_OPEN, "clipboardBusy"),
            (CLIPBRD_E_CANT_SET, "otherError"),
        ] {
            let error = PlatformError::from(NativeExtensionsError::from(Error::from(code)));
            assert_eq!(error.code, "super_native_extensions_error");
            assert_eq!(error.detail, Value::from(detail));
            assert!(error.message.unwrap().contains(&code.to_string()));
        }
    }
}

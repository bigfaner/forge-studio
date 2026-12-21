//! 同步规格服务放 `std::sync::Mutex` 并经 `spawn_blocking` 调用，锁不跨 `.await` 持有。

use std::sync::{Arc, Mutex};

use forge_spec::service::SpecService;

use crate::errors::ForgeMcpError;

#[derive(Debug, Clone)]
pub struct BlockingDb {
    service: Arc<Mutex<SpecService>>,
    shared: forge_db::SharedConn,
}

impl BlockingDb {
    #[must_use]
    pub fn new(service: SpecService) -> Self {
        let shared = service.shared_conn();
        Self {
            service: Arc::new(Mutex::new(service)),
            shared,
        }
    }

    #[must_use]
    pub fn shared_conn(&self) -> forge_db::SharedConn {
        Arc::clone(&self.shared)
    }

    pub async fn call<T, E>(
        &self,
        f: impl FnOnce(&SpecService) -> Result<T, E> + Send + 'static,
    ) -> Result<T, E>
    where
        T: Send + 'static,
        E: Send + 'static + From<ForgeMcpError>,
    {
        let service = Arc::clone(&self.service);
        let joined = tokio::task::spawn_blocking(move || {
            let Ok(guard) = service.lock() else {
                return Err(ForgeMcpError::poisoned_lock(
                    "服务锁中毒：内部服务对象在 panic 后不可信，本次调用不执行",
                )
                .into());
            };
            f(&guard)
        })
        .await;
        match joined {
            Ok(result) => result,
            Err(e) => Err(ForgeMcpError::blocking(e.to_string()).into()),
        }
    }
}

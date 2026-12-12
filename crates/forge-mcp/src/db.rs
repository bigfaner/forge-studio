//! 同步规格服务的异步包装：服务对象（含进程内单连接）放 `std::sync::Mutex`，
//! 调用经 `spawn_blocking`，锁只在阻塞闭包内被持有与释放。

use std::sync::{Arc, Mutex};

use forge_spec::service::SpecService;

use crate::errors::ForgeMcpError;

/// 阻塞库包装：被护的整段工作是同步代码，在阻塞线程池里跑，
/// 不跨任何 `.await` 持锁。
#[derive(Debug, Clone)]
pub struct BlockingDb {
    service: Arc<Mutex<SpecService>>,
}

impl BlockingDb {
    /// 包装一个由装配点开好的规格服务（服务对象始终由 forge-mcp 持有）。
    #[must_use]
    pub fn new(service: SpecService) -> Self {
        Self {
            service: Arc::new(Mutex::new(service)),
        }
    }

    /// 在阻塞线程池里持锁调用同步服务，闭包收 `&SpecService`。
    ///
    /// # Errors
    /// 闭包自身的错误原样上抛；任务 panic 或阻塞池关闭时经
    /// [`ForgeMcpError`] 的内部码上抛。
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

// Copyright 2026 Google LLC
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Developer runner entrypoint for the semantic-class golden calibration harness.

use canon_clerk::bench::calibration_cli::{ClassifyCalibrationCli, run_classify_calibration_cli};
use clap::Parser;

/// Spawns a background POSIX termination signal watcher (`SIGINT` -> `130`, `SIGTERM` -> `143`).
fn spawn_signal_watcher() {
    let _ = std::thread::Builder::new()
        .name("calibration-signal-watcher".to_string())
        .spawn(|| {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            rt.block_on(async {
                let _int_handle = tokio::spawn(async {
                    if tokio::signal::ctrl_c().await.is_ok() {
                        std::process::exit(130);
                    }
                });
                #[cfg(unix)]
                let _term_handle = tokio::spawn(async {
                    use tokio::signal::unix::{SignalKind, signal};
                    if let Ok(mut sigterm) = signal(SignalKind::terminate()) {
                        let _ = sigterm.recv().await;
                        std::process::exit(143);
                    }
                });
                std::future::pending::<()>().await;
            });
        });
}

fn main() {
    spawn_signal_watcher();
    match ClassifyCalibrationCli::try_parse() {
        Ok(cli) => {
            if let Err(err) = run_classify_calibration_cli(&cli) {
                if !err.is_silent() {
                    eprintln!("error: {err}");
                }
                std::process::exit(err.exit_code());
            }
        }
        Err(err) => {
            let exit_code = if err.use_stderr() { 2 } else { 0 };
            let _ = err.print();
            std::process::exit(exit_code);
        }
    }
}

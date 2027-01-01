// Copyright Concurrent Technologies Corporation 2026
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

#![forbid(unsafe_code)]

use clap::Parser;

use fapolicy_gui::cli::Options;

fn main() -> gtk::glib::ExitCode {
    let options = Options::parse();

    env_logger::Builder::new()
        .filter_level(options.log_filter())
        // RUST_LOG still wins for targeted debugging, e.g. RUST_LOG=fapolicy_daemon=trace
        .parse_default_env()
        .init();

    println!("fapolicy-analyzer v{}", env!("CARGO_PKG_VERSION"));

    fapolicy_gui::run(options)
}

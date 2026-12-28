/*
 * Copyright Concurrent Technologies Corporation 2023
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use nom::error::{ErrorKind, ParseError};
use thiserror::Error;

#[derive(Error, Clone, Debug)]
#[non_exhaustive]
pub enum Error {
    #[error("General config error")]
    General,

    #[error("Config entry should be lhs=rhs")]
    MalformedConfig,

    #[error("{0} is an unknown lhs value")]
    InvalidLhs(String),

    #[error("Expected rhs to be of type")]
    InvalidRhs,

    #[error("Expected data: {0}")]
    Unexpected(String),

    #[error("Expected 0 or 1")]
    ExpectedBool,

    #[error("Expected unsigned decimal number")]
    ExpectedNumber,

    #[error("decision_threads must be an integer from 1 through 32")]
    ExpectedDecisionThreads,

    #[error("Expected db_max_size to be auto or an unsigned size in MiB")]
    ExpectedDatabaseSize,

    #[error("Expected string")]
    ExpectedString,

    #[error("Expected string list")]
    ExpectedStringList,

    #[error("Choose trust backends from rpmdb, file and debdb")]
    ExpectedTrustBackendList,

    #[error("Choose an integrity mode (none, size, ima or sha256)")]
    ExpectedIntegritySource,

    #[error("Expected reset_strategy to be never, auto or manual")]
    ExpectedResetStrategy,

    #[error("Expected timing_collection to be off or manual")]
    ExpectedTimingCollection,

    #[error("Expected ignore_mounts to be a comma-separated list of absolute mount paths")]
    ExpectedIgnoreMounts,

    #[error("Unknown trust backend {0}")]
    UnknownTrustBackend(String),
}

impl<I> ParseError<I> for Error {
    fn from_error_kind(_: I, _: ErrorKind) -> Self {
        Error::General
    }

    fn append(_: I, _: ErrorKind, other: Self) -> Self {
        other
    }
}

/*
 * Copyright Concurrent Technologies Corporation 2023
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::error::Error;
use crate::event::Event;
use crate::{
    auparse_destroy, auparse_first_record, auparse_get_type, auparse_next_event,
    auparse_next_record, auparse_state_t, with_auparse,
};
use std::ptr::NonNull;

pub struct Cursor {
    au: NonNull<auparse_state_t>,
}

impl Cursor {
    pub fn new(au: NonNull<auparse_state_t>) -> Self {
        Cursor { au }
    }

    /// Scan all records in each linked event before deciding to skip it.
    /// Only copy matching groups, which are rare on a system audit log.
    pub fn next_matching(
        &mut self,
        keep: impl Fn(u32) -> bool,
        skipped: &mut usize,
    ) -> Result<Option<Event>, Error> {
        let au = self.au.as_ptr();
        // SAFETY: this cursor owns the live auparse handle. No native
        // references escape a call or survive a move to the next event.
        unsafe {
            loop {
                match with_auparse(|| auparse_next_event(au)) {
                    1 => (),
                    0 => return Ok(None),
                    _ => return Err(Error::GeneralFail("Failed to read audit event".into())),
                }
                if with_auparse(|| auparse_first_record(au)) == 1 {
                    loop {
                        let kind = with_auparse(|| auparse_get_type(au) as u32);
                        if keep(kind) {
                            return Ok(Some(with_auparse(|| Event::new(self.au))));
                        }
                        if with_auparse(|| auparse_next_record(au)) != 1 {
                            break;
                        }
                    }
                }
                *skipped += 1;
            }
        }
    }
}

impl Iterator for Cursor {
    type Item = Event;

    fn next(&mut self) -> Option<Self::Item> {
        self.next_matching(|_| true, &mut 0).ok().flatten()
    }
}

impl Drop for Cursor {
    fn drop(&mut self) {
        with_auparse(|| unsafe { auparse_destroy(self.au.as_ptr()) });
    }
}

/*
 * Copyright Concurrent Technologies Corporation 2023
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::error::Error;
use crate::{
    audit_elf_to_machine, audit_syscall_to_name, auparse_first_field, auparse_first_record,
    auparse_get_field_name, auparse_get_field_str, auparse_get_line_number, auparse_get_milli,
    auparse_get_record_text, auparse_get_serial, auparse_get_time, auparse_get_type,
    auparse_next_field, auparse_next_record, auparse_state_t,
};
use std::ffi::{c_char, CStr};
use std::ptr::NonNull;

pub struct Record {
    pub kind: u32,
    pub text: String,
    pub line: usize,
    pub fields: Vec<(String, String)>,
}

impl Record {
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

/// Owned snapshot of the records sharing one auparse event ID.
pub struct Event {
    seconds: i64,
    pub millis: u32,
    pub serial: u64,
    pub records: Vec<Record>,
}

unsafe fn copy(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    Some(CStr::from_ptr(ptr).to_string_lossy().into_owned())
}

/// Resolve the number on the architecture recorded by the kernel.
pub fn syscall_name(arch: u32, syscall: i32) -> Option<String> {
    // SAFETY: libaudit returns a static string or NULL for unsupported calls.
    unsafe {
        let machine = audit_elf_to_machine(arch);
        if machine < 0 || syscall < 0 {
            return None;
        }
        copy(audit_syscall_to_name(syscall, machine))
    }
}

impl Event {
    #[allow(clippy::useless_conversion)]
    pub(crate) unsafe fn new(au: NonNull<auparse_state_t>) -> Self {
        let au = au.as_ptr();
        let mut records = Vec::new();
        let mut present = auparse_first_record(au);
        while present == 1 {
            let kind = auparse_get_type(au) as u32;
            let text = copy(auparse_get_record_text(au)).unwrap_or_default();
            let mut fields = Vec::new();
            let mut next = auparse_first_field(au);
            while next == 1 {
                if let (Some(key), Some(value)) = (
                    copy(auparse_get_field_name(au)),
                    copy(auparse_get_field_str(au)),
                ) {
                    fields.push((key, value));
                }
                next = auparse_next_field(au);
            }
            records.push(Record {
                kind,
                text,
                fields,
                line: auparse_get_line_number(au) as usize,
            });
            present = auparse_next_record(au);
        }
        Self {
            seconds: auparse_get_time(au).into(),
            millis: auparse_get_milli(au),
            serial: auparse_get_serial(au).into(),
            records,
        }
    }

    pub fn t0(&self) -> u32 {
        self.records.first().map_or(0, |r| r.kind)
    }

    pub fn ts(&self) -> i64 {
        self.seconds
    }

    pub fn int(&self, name: &str) -> Result<i32, Error> {
        self.str(name)?
            .parse()
            .map_err(|_| Error::AuditFieldInvalid(name.into()))
    }

    pub fn str(&self, name: &str) -> Result<String, Error> {
        self.records
            .iter()
            .rev()
            .find_map(|r| r.field(name))
            .map(str::to_owned)
            .ok_or_else(|| Error::AuditFieldNotFound(name.into()))
    }
}

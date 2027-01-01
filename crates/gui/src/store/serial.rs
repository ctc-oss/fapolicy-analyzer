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

//! Main-loop FIFO for draft operations. Dropping a waiting future removes its
//! reservation, including when a window is destroyed before a worker finishes.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::poll_fn;
use std::rc::Rc;
use std::task::{Poll, Waker};

type Waiter = Rc<RefCell<Option<Waker>>>;

#[derive(Default)]
pub(super) struct Queue(RefCell<VecDeque<Waiter>>);

#[must_use = "hold the reservation through the store transition"]
pub(crate) struct Mutation<'a> {
    queue: &'a Queue,
    waiter: Waiter,
}

impl Queue {
    pub(super) fn busy(&self) -> bool {
        !self.0.borrow().is_empty()
    }

    pub(super) async fn acquire(&self) -> Mutation<'_> {
        let ticket = Mutation {
            queue: self,
            waiter: Waiter::default(),
        };
        self.0.borrow_mut().push_back(ticket.waiter.clone());
        poll_fn(|cx| {
            if self
                .0
                .borrow()
                .front()
                .is_some_and(|w| Rc::ptr_eq(w, &ticket.waiter))
            {
                Poll::Ready(())
            } else {
                ticket.waiter.replace(Some(cx.waker().clone()));
                Poll::Pending
            }
        })
        .await;
        ticket
    }
}

impl Drop for Mutation<'_> {
    fn drop(&mut self) {
        let mut queue = self.queue.0.borrow_mut();
        if queue.front().is_some_and(|w| Rc::ptr_eq(w, &self.waiter)) {
            queue.pop_front();
            let next = queue.front().and_then(|w| w.take());
            drop(queue);
            if let Some(waker) = next {
                waker.wake();
            }
        } else {
            queue.retain(|w| !Rc::ptr_eq(w, &self.waiter));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::pin::pin;
    use std::task::Context;

    #[test]
    fn waiting_cancellation_never_lets_a_later_save_pass_the_writer() {
        let queue = Queue::default();
        let mut cx = Context::from_waker(Waker::noop());
        let mut first = pin!(queue.acquire());
        let mut cancelled = Box::pin(queue.acquire());
        let mut third = pin!(queue.acquire());
        let Poll::Ready(guard) = first.as_mut().poll(&mut cx) else {
            panic!("first reservation")
        };
        assert!(cancelled.as_mut().poll(&mut cx).is_pending());
        assert!(third.as_mut().poll(&mut cx).is_pending());
        drop(cancelled);
        assert!(third.as_mut().poll(&mut cx).is_pending());
        drop(guard);
        assert!(third.as_mut().poll(&mut cx).is_ready());
        assert!(!queue.busy());
    }
}

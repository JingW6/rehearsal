//! A budget that is reserved before the call and settled after it (Build 5, `[Budget]`).
//!
//! Each call reserves the most it can cost before it is sent, in the same step as the
//! check, so two calls can never both fit into the same room. When the reply comes, the
//! reservation is replaced by what the reply used. What was spent is the sum of the call
//! log; reservations live only while their calls are in flight.

use std::sync::Mutex;

use crate::settings::Money;

pub(crate) struct Budget {
    limit: Money,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    spent: Money,
    reserved: Money,
}

/// Not enough budget is left.
pub(crate) struct Short {
    pub needed: Money,
    pub left: Money,
}

impl Budget {
    pub(crate) fn new(limit: Money, spent: Money) -> Budget {
        Budget {
            limit,
            state: Mutex::new(State {
                spent,
                reserved: Money::ZERO,
            }),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn short(&self, s: &State, needed: Money) -> Option<Short> {
        let left = self.limit.minus(s.spent.plus(s.reserved));
        (needed > left).then_some(Short { needed, left })
    }

    /// Check and set aside `amount` in one step.
    pub(crate) fn reserve(&self, amount: Money) -> Result<(), Short> {
        let mut s = self.state();
        if let Some(short) = self.short(&s, amount) {
            return Err(short);
        }
        s.reserved = s.reserved.plus(amount);
        Ok(())
    }

    /// Check without setting anything aside: the first wording, for the property tests.
    pub(crate) fn check(&self, amount: Money) -> Result<(), Short> {
        match self.short(&self.state(), amount) {
            Some(short) => Err(short),
            None => Ok(()),
        }
    }

    /// Release a reservation and record what the call cost.
    pub(crate) fn settle(&self, reserved: Money, cost: Money) {
        let mut s = self.state();
        s.reserved = s.reserved.minus(reserved);
        s.spent = s.spent.plus(cost);
    }

    /// Spent, and set aside for calls in flight.
    pub(crate) fn committed(&self) -> Money {
        let s = self.state();
        s.spent.plus(s.reserved)
    }

    pub(crate) fn left(&self) -> Money {
        self.limit.minus(self.committed())
    }
}

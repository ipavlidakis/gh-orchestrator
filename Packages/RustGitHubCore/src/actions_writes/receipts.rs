use super::{Binding, Phase, RetryAuthority, RetryEffectId, RetryError, RetryTarget};
use crate::dashboard::DashboardGeneration;
use crate::reads::ReadScope;
use std::collections::{BTreeMap, VecDeque};

const RECEIPT_CAPACITY: usize = 128;
const COMMAND_CAPACITY: usize = 16_384;
const ACTIVE_CAPACITY: usize = 32;

#[derive(Default)]
pub(super) struct Receipts {
    commands: BTreeMap<u128, DashboardGeneration>,
    entries: BTreeMap<u128, Receipt>,
    order: VecDeque<u128>,
}

impl Receipts {
    pub fn begin(
        &mut self,
        command: u128,
        target: RetryTarget,
        binding: Binding,
    ) -> Result<&Receipt, RetryError> {
        if self.commands.contains_key(&command) {
            return Err(RetryError::AlreadySubmitted);
        }
        if self.commands.len() == COMMAND_CAPACITY {
            return Err(RetryError::CapacityExceeded);
        }
        if self.entries.len() == RECEIPT_CAPACITY {
            let index = self
                .order
                .iter()
                .position(|id| {
                    let entry = &self.entries[id];
                    entry.write.is_none() && entry.observation.is_none()
                })
                .ok_or(RetryError::CapacityExceeded)?;
            self.entries.remove(&self.order.remove(index).unwrap());
        }
        self.commands.insert(command, binding.generation());
        self.order.push_back(command);
        Ok(self.entries.entry(command).or_insert(Receipt {
            target,
            binding,
            write: None,
            observation: None,
            accepted: false,
            checked: false,
        }))
    }

    pub fn check_overlap(&self, command: u128) -> Result<(), RetryError> {
        let requested = &self.entries[&command];
        let mut active = 0;
        for entry in self.entries.values().filter(|entry| entry.write.is_some()) {
            active += 1;
            if active == ACTIVE_CAPACITY || entry.overlaps(requested) {
                return Err(RetryError::RetryInProgress);
            }
        }
        Ok(())
    }

    pub fn get(&self, command: u128) -> Option<&Receipt> {
        self.entries.get(&command)
    }

    pub fn get_mut(&mut self, command: u128) -> Option<&mut Receipt> {
        self.entries.get_mut(&command)
    }

    pub fn retire(&mut self, matches: impl Fn(DashboardGeneration) -> bool) {
        self.commands.retain(|_, generation| !matches(*generation));
        self.entries.retain(|id, _| self.commands.contains_key(id));
        self.order.retain(|id| self.entries.contains_key(id));
    }
}

pub(super) struct Receipt {
    pub target: RetryTarget,
    pub binding: Binding,
    pub write: Option<(Ticket, Phase)>,
    pub observation: Option<(Ticket, ReadScope)>,
    pub accepted: bool,
    pub checked: bool,
}

impl Receipt {
    pub fn run_id(&self) -> i64 {
        match self.target {
            RetryTarget::DashboardJob { run_id, .. } => run_id,
            RetryTarget::FailedJobs { .. } => self.binding.displayed_run.unwrap().id,
        }
    }

    pub fn matches(&self, target: &RetryTarget, binding: &Binding) -> bool {
        self.target == *target && self.binding.same_occurrence(binding)
    }

    pub fn revalidate(
        &self,
        authority: &impl RetryAuthority,
        scope: ReadScope,
    ) -> Result<(), RetryError> {
        let current = Binding::resolve(authority, &self.target)?;
        if current.scope != scope {
            return Err(RetryError::ChangedSession);
        }
        if !self.binding.same_occurrence(&current) {
            return Err(RetryError::ExpiredReference);
        }
        Ok(())
    }

    pub fn check_effect(
        &self,
        authority: &impl RetryAuthority,
        id: RetryEffectId,
    ) -> Result<(), RetryError> {
        let scope = match (&self.write, &self.observation) {
            (Some((ticket, _)), _) if ticket.id == id => self.binding.scope,
            (_, Some((ticket, scope))) if ticket.id == id => *scope,
            _ => return Err(RetryError::Cancelled),
        };
        self.revalidate(authority, scope)
    }

    pub fn ticket(&mut self, id: RetryEffectId) -> Option<&mut Ticket> {
        match (&mut self.write, &mut self.observation) {
            (Some((ticket, _)), _) if ticket.id == id => Some(ticket),
            (_, Some((ticket, _))) if ticket.id == id => Some(ticket),
            _ => None,
        }
    }

    pub fn take_observation(&mut self, id: RetryEffectId) -> Option<ReadScope> {
        take_admitted(&mut self.observation, id)
    }

    pub fn take_phase(&mut self, id: RetryEffectId) -> Option<Phase> {
        take_admitted(&mut self.write, id)
    }

    pub fn abandon(&mut self, id: RetryEffectId) {
        if self
            .write
            .as_ref()
            .is_some_and(|(ticket, _)| ticket.id == id)
        {
            self.write = None;
        }
        if self
            .observation
            .as_ref()
            .is_some_and(|(ticket, _)| ticket.id == id)
        {
            self.observation = None;
        }
    }

    fn overlaps(&self, other: &Self) -> bool {
        if self.binding.generation() != other.binding.generation()
            || self.run_id() != other.run_id()
        {
            return false;
        }
        let address = self.binding.origin.address();
        let other_address = other.binding.origin.address();
        if !address.owner.eq_ignore_ascii_case(&other_address.owner)
            || !address
                .repository
                .eq_ignore_ascii_case(&other_address.repository)
        {
            return false;
        }
        match (&self.target, &other.target) {
            (
                RetryTarget::DashboardJob { job_id, .. },
                RetryTarget::DashboardJob {
                    job_id: other_job, ..
                },
            ) => job_id == other_job,
            (RetryTarget::FailedJobs { .. }, RetryTarget::FailedJobs { .. }) => {
                self.binding.displayed_run.unwrap().attempt
                    == other.binding.displayed_run.unwrap().attempt
            }
            _ => true,
        }
    }
}

pub(super) struct Ticket {
    id: RetryEffectId,
    admitted: bool,
}

impl Ticket {
    pub fn new(id: RetryEffectId) -> Self {
        Self {
            id,
            admitted: false,
        }
    }

    pub fn claim(&mut self) -> Result<(), RetryError> {
        if self.admitted {
            return Err(RetryError::AlreadySubmitted);
        }
        self.admitted = true;
        Ok(())
    }
}

fn take_admitted<T>(slot: &mut Option<(Ticket, T)>, id: RetryEffectId) -> Option<T> {
    if slot
        .as_ref()
        .is_some_and(|(ticket, _)| ticket.id == id && ticket.admitted)
    {
        return slot.take().map(|(_, value)| value);
    }
    None
}

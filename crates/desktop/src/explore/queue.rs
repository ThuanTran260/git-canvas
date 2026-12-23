//! The calls of `gh` that Explore has going: a few at once, the rest in line.

use std::collections::{HashMap, VecDeque};

use super::load::{Request, Ticket};

/// Most `gh` processes at the same time.
pub const MAX_CALLS: usize = 4;

/// The `gh` processes a request starts at once.
fn calls(request: &Request) -> usize {
    match request {
        // Files from one, pull requests and comments from the other.
        Request::Commit(..) => 2,
        _ => 1,
    }
}

#[derive(Default)]
pub struct Queue {
    waiting: VecDeque<Ticket>,
    /// The calls of each ticket that runs. One nobody wants any more still counts: its
    /// processes are there until they end.
    running: HashMap<u64, usize>,
}

impl Queue {
    pub fn add(&mut self, tickets: Vec<Ticket>) {
        self.waiting.extend(tickets);
    }

    /// Takes the tickets that may run now out of the line, in order. Those that are not `wanted`
    /// any more never run.
    pub fn start(&mut self, wanted: impl Fn(u64) -> bool) -> Vec<Ticket> {
        self.waiting.retain(|ticket| wanted(ticket.id));
        let mut out = Vec::new();
        while let Some(ticket) = self.waiting.pop_front() {
            let calls = calls(&ticket.request);
            if self.running.values().sum::<usize>() + calls > MAX_CALLS {
                self.waiting.push_front(ticket);
                break;
            }
            self.running.insert(ticket.id, calls);
            out.push(ticket);
        }
        out
    }

    pub fn done(&mut self, id: u64) {
        self.running.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use git_canvas_core::browse::{RepoId, Sha};

    use super::*;

    fn repo() -> RepoId {
        RepoId::parse("me/app").expect("repo")
    }

    fn history(id: u64) -> Ticket {
        Ticket { id, request: Request::History(repo(), None) }
    }

    fn commit(id: u64) -> Ticket {
        let sha = Sha::parse(&"a".repeat(40)).expect("sha");
        Ticket { id, request: Request::Commit(repo(), sha) }
    }

    fn ids(tickets: Vec<Ticket>) -> Vec<u64> {
        tickets.into_iter().map(|ticket| ticket.id).collect()
    }

    #[test]
    fn four_run_at_once_and_the_rest_follow_in_order() {
        let mut queue = Queue::default();
        queue.add((1..=6).map(history).collect());
        assert_eq!(ids(queue.start(|_| true)), [1, 2, 3, 4]);
        assert!(queue.start(|_| true).is_empty(), "no room");
        queue.done(3);
        assert_eq!(ids(queue.start(|_| true)), [5]);
        queue.done(3);
        assert!(queue.start(|_| true).is_empty(), "one end makes room once");
        queue.done(1);
        assert_eq!(ids(queue.start(|_| true)), [6]);
    }

    #[test]
    fn a_commit_counts_as_the_two_calls_it_makes_and_nothing_overtakes_it() {
        let mut queue = Queue::default();
        queue.add(vec![history(1), commit(2), commit(3), history(4)]);
        assert_eq!(ids(queue.start(|_| true)), [1, 2]);
        queue.done(1);
        assert_eq!(ids(queue.start(|_| true)), [3]);
        queue.done(2);
        assert_eq!(ids(queue.start(|_| true)), [4]);
    }

    #[test]
    fn what_nobody_wants_any_more_never_runs_but_what_runs_keeps_its_place() {
        let mut queue = Queue::default();
        queue.add((1..=6).map(history).collect());
        assert_eq!(ids(queue.start(|_| true)), [1, 2, 3, 4]);
        queue.add(vec![history(7)]);
        assert!(queue.start(|id| id == 7).is_empty(), "the first four still run");
        for id in 1..=4 {
            queue.done(id);
        }
        assert_eq!(ids(queue.start(|_| true)), [7]);
    }
}

//! One-dimensional wave function collapse on a wall contour, independent
//! of the map and simulation RNGs. Each site is a bay or a curved elbow.
//! The two sockets describe the cross section at its start and end.
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Socket {
    Closed,
    Single,
    Twin,
}

use Socket::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Part {
    pub inlet: Socket,
    pub outlet: Socket,
}

// Each ordered pair has a physical transition. Elbows can only carry a
// constant profile. A free chain of elbows therefore always accepts the
// socket of its nearest collapsed neighbour. A bay can bridge any two.
// No retries or exponential backtracking at level load.
const PARTS: [Part; 9] = [
    Part {
        inlet: Closed,
        outlet: Closed,
    },
    Part {
        inlet: Single,
        outlet: Single,
    },
    Part {
        inlet: Twin,
        outlet: Twin,
    },
    Part {
        inlet: Closed,
        outlet: Single,
    },
    Part {
        inlet: Single,
        outlet: Closed,
    },
    Part {
        inlet: Single,
        outlet: Twin,
    },
    Part {
        inlet: Twin,
        outlet: Single,
    },
    Part {
        inlet: Closed,
        outlet: Twin,
    },
    Part {
        inlet: Twin,
        outlet: Closed,
    },
];
const WEIGHTS: [u32; 9] = [3, 6, 5, 4, 4, 3, 3, 2, 2];
const THROUGH: u16 = 0b111;
const ALL: u16 = (1 << PARTS.len()) - 1;

fn matching(test: impl Fn(Part) -> bool) -> u16 {
    PARTS
        .iter()
        .enumerate()
        .fold(0, |mask, (i, &p)| mask | ((test(p) as u16) << i))
}

fn options(mut mask: u16) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let i = mask.trailing_zeros();
        mask &= mask - 1;
        Some(i as usize)
    })
}

fn propagate(domains: &mut [u16], closed: bool, queue: &mut VecDeque<usize>) {
    let n = domains.len();
    while let Some(i) = queue.pop_front() {
        for forward in [false, true] {
            if !closed && (if forward { i == n - 1 } else { i == 0 }) {
                continue;
            }
            let j = if forward {
                (i + 1) % n
            } else {
                (i + n - 1) % n
            };
            let allowed = matching(|p| {
                options(domains[i]).any(|k| {
                    if forward {
                        PARTS[k].outlet == p.inlet
                    } else {
                        PARTS[k].inlet == p.outlet
                    }
                })
            });
            let next = domains[j] & allowed;
            if next != domains[j] {
                debug_assert_ne!(next, 0);
                domains[j] = next;
                queue.push_back(j);
            }
        }
    }
}

pub(super) fn collapse(elbows: &[bool], closed: bool, seed: u32) -> Vec<Part> {
    if elbows.is_empty() {
        return Vec::new();
    }
    let n = elbows.len();
    // With at most one flexible site on a ring, it must match itself.
    let ring = closed && elbows.iter().filter(|&&x| !x).count() < 2;
    let mut wave: Vec<_> = elbows
        .iter()
        .map(|&bend| if bend || ring { THROUGH } else { ALL })
        .collect();
    let mut queue = VecDeque::new();
    if !closed {
        wave[0] &= matching(|p| p.inlet == Closed);
        wave[n - 1] &= matching(|p| p.outlet == Closed);
        queue.extend([0, n - 1]);
        propagate(&mut wave, closed, &mut queue);
    }
    let mut state = seed.max(1);
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    // Minimum remaining entropy by number of possible modules, seeded
    // tie-breaking so an arbitrary start of a loop has no visual seam.
    let mut unresolved: Vec<_> = (0..n).collect();
    while !unresolved.is_empty() {
        let start = random() as usize % unresolved.len();
        let Some(&i) = unresolved[start..]
            .iter()
            .chain(&unresolved[..start])
            .min_by_key(|&&i| wave[i].count_ones())
        else {
            break;
        };
        let total: u32 = options(wave[i]).map(|k| WEIGHTS[k]).sum();
        let mut draw = random() % total;
        for k in options(wave[i]) {
            if draw < WEIGHTS[k] {
                wave[i] = 1 << k;
                break;
            }
            draw -= WEIGHTS[k];
        }
        queue.push_back(i);
        propagate(&mut wave, closed, &mut queue);
        unresolved.retain(|&j| wave[j].count_ones() > 1);
    }
    wave.into_iter()
        .map(|mask| PARTS[mask.trailing_zeros() as usize])
        .collect()
}

#[cfg(test)]
#[path = "wave_tests.rs"]
mod tests;

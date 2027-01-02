//! An underdamped spring, described as UIKit does: a response in seconds and a damping ratio.
//! It may pass its target before it comes to rest, which is what makes a droplet
//! look liquid.

use std::f32::consts::TAU;
use std::sync::atomic::{AtomicU8, Ordering};

/// How everything moves: its springs as they are made, without a swing, or looser.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Snappy,
    Smooth,
    Bouncy,
}

/// That, and how far things stretch on their way and in the hand, in twentieths: 20 as they are made, 30 at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Feel {
    pub kind: Kind,
    pub elasticity: u8,
}

impl Kind {
    /// In the order they are offered in.
    pub const ALL: [Self; 3] = [Self::Snappy, Self::Smooth, Self::Bouncy];

    pub fn name(self) -> &'static str {
        ["snappy", "smooth", "bouncy"][self as usize]
    }
}

impl Default for Feel {
    fn default() -> Self {
        Self::of(Kind::Snappy)
    }
}

impl Feel {
    pub const MOST: u8 = 30;

    /// One as it comes.
    pub const fn of(kind: Kind) -> Self {
        Self { kind, elasticity: [20, 12, 27][kind as usize] }
    }

    pub const fn packed(self) -> u8 {
        self.elasticity | (self.kind as u8) << 5
    }

    pub fn unpacked(v: u8) -> Self {
        Self { kind: Kind::ALL[(v >> 5).min(2) as usize], elasticity: (v & 31).min(Self::MOST) }
    }

    /// A spring of this damping in it. One that does not swing never does.
    fn damped(self, damping: f32) -> f32 {
        match self.kind {
            _ if damping > 0.9995 => damping,
            Kind::Snappy => damping,
            Kind::Smooth => 1.0,
            Kind::Bouncy => (damping - 0.15).max(damping.min(0.35)),
        }
    }
}

static FEEL: AtomicU8 = AtomicU8::new(Feel::of(Kind::Snappy).packed());

pub fn choose(feel: Feel) {
    FEEL.store(feel.packed(), Ordering::Relaxed);
}

pub fn chosen() -> Feel {
    Feel::unpacked(FEEL.load(Ordering::Relaxed))
}

/// How far things stretch: 1 as they are made.
pub fn elasticity() -> f32 {
    f32::from(chosen().elasticity) / 20.0
}

/// How close to its target a share or a scale counts as there, and a length in DIPs: nobody sees a
/// fortieth of a pixel, and drawing until it is gone costs a third of a motion's frames.
pub const FINE: f32 = 0.0005;
pub const LENGTH: f32 = 0.025;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
}

impl Spring {
    pub const fn at(x: f32) -> Self {
        Self { x, v: 0.0 }
    }

    /// One step of `dt` seconds toward `target`, solved exactly, so the path does not depend on the
    /// frame rate. False once at rest.
    pub fn step(&mut self, target: f32, response: f32, damping: f32, dt: f32) -> bool {
        self.step_within(FINE, target, response, damping, dt)
    }

    /// As [`Self::step`], at rest once within `slack` of the target.
    pub fn step_within(&mut self, slack: f32, target: f32, response: f32, damping: f32, dt: f32) -> bool {
        let damping = chosen().damped(damping);
        let w = TAU / response;
        let d = self.x - target;
        let e = (-damping * w * dt).exp();
        if damping > 0.9995 {
            let b = self.v + w * d;
            self.x = target + (d + b * dt) * e;
            self.v = (self.v - w * b * dt) * e;
        } else {
            let wd = w * (1.0 - damping * damping).sqrt();
            let b = (self.v + damping * w * d) / wd;
            let (sin, cos) = (wd * dt).sin_cos();
            let x = (d * cos + b * sin) * e;
            self.x = target + x;
            self.v = e * wd * (b * cos - d * sin) - damping * w * x;
        }
        // Far from zero, as deep in a long list, a number has no finer steps than this.
        let slack = slack.max(target.abs() * 16.0 * f32::EPSILON);
        let moving = (self.x - target).abs() > slack || self.v.abs() > 10.0 * slack;
        if !moving {
            *self = Self::at(target);
        }
        moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_to_rest_far_from_zero_too() {
        for goal in [1.0, 777.7, 16_383.3, 98_765.4, 900_001.0] {
            for (response, damping) in [(0.08, 1.0), (0.2, 1.0), (0.4, 0.8)] {
                let mut s = Spring::at(goal - 480.0);
                let frames = (0..1200).take_while(|_| s.step(goal, response, damping, 1.0 / 240.0)).count();
                assert!(frames < 1200, "{goal} {response} {damping}");
                assert_eq!(s.x, goal);
            }
        }
    }

    #[test]
    fn the_path_is_the_same_at_60_and_240_hz() {
        for damping in [0.75, 1.0] {
            let at = |hz: f32| {
                let mut s = Spring::at(0.0);
                for _ in 0..(0.1 * hz) as usize {
                    s.step(100.0, 0.35, damping, 1.0 / hz);
                }
                s.x
            };
            assert!((at(60.0) - at(240.0)).abs() < 0.1);
        }
    }

    #[test]
    fn a_feel_loosens_or_calms_only_what_swings() {
        for kind in Kind::ALL {
            let feel = Feel::of(kind);
            assert_eq!(Feel::unpacked(feel.packed()), feel);
            assert_eq!(feel.damped(1.0), 1.0);
        }
        let of = |kind| Feel::of(kind).damped(0.75);
        assert_eq!((of(Kind::Snappy), of(Kind::Smooth)), (0.75, 1.0));
        assert!((of(Kind::Bouncy) - 0.6).abs() < 1e-5);
        assert_eq!(Feel::of(Kind::Bouncy).damped(0.3), 0.3, "never looser than it was made, where that is loose");
    }

    #[test]
    fn it_passes_its_target_once_loose_and_never_when_critical() {
        let peak = |damping| {
            let (mut s, mut peak) = (Spring::at(0.0), 0.0f32);
            while s.step(100.0, 0.35, damping, 1.0 / 165.0) {
                peak = peak.max(s.x);
            }
            assert_eq!(s.x, 100.0);
            peak
        };
        assert!(peak(0.75) > 101.0);
        assert!(peak(1.0) <= 100.01);
    }
}

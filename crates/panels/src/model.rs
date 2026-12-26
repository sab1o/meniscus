/// How it stands with the history Windows keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum History {
    /// Windows has yet to say. Until then nothing is shown, not even that there is nothing.
    Unknown,
    Off,
    Denied,
    On,
}

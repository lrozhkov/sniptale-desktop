//! One isolated composition document per offline job.

#[cfg(windows)]
mod isolation;
mod policy;
#[cfg(windows)]
mod requests;
#[cfg(windows)]
mod surface;
#[cfg(test)]
mod tests;

#[cfg(all(windows, not(test)))]
pub(super) use surface::available;
#[cfg(windows)]
pub(super) use surface::compose;

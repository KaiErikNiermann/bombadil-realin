//! Run [Bombadil](https://github.com/antithesishq/bombadil) tests with real window-system
//! pointer input instead of Chrome DevTools Protocol input.
//!
//! - [`proxy`]: a CDP proxy that carries out `Input.dispatchMouseEvent` as XTest events.
//! - [`bidi`]: the same for WebDriver BiDi, for Firefox.
//! - [`translate`]: the pure mapping from CDP mouse events to pointer steps.
//! - [`harness`]: Xvfb, headed Chrome, a page server and Bombadil for one run.
//! - [`report`]: summaries of run folders.
//! - [`events`]: a run's input events, each with the Bombadil action it belongs to.
//! - [`view`]: a page for looking through a run, action by action.

pub mod bidi;
pub mod clicks;
pub mod doctor;
pub mod eis;
pub mod events;
pub mod harness;
pub mod health;
pub mod inject;
pub mod keys;
pub mod options;
pub mod proxy;
mod relay;
pub mod report;
#[cfg(test)]
mod stepped_clock;
pub mod translate;
pub mod view;
pub mod xinput;

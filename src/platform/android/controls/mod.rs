//! The shared builders realized as Compose nodes. Each control: a [`Kind`], a `layout` that asks
//! Kotlin's `Metrics` for its size, and a `paint` that places its node, writes changed props and
//! routes its events.

mod switch;

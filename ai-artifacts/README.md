---
description: Navigation index for Thoughtbox domain language, system architecture, type reference, decision records and historical archives.
---

# Thoughtbox knowledge base

This directory holds maintainer-focused architecture documentation for Thoughtbox. Every document reflects the current implementation at the crate, subsystem and canonical type level so references stay accurate as individual files evolve.

## Core documentation

- [Domain context glossary](CONTEXT.md) defines canonical Thoughtbox concepts, distinguishes easily confused terms and includes a conceptual domain model diagram.
- [System architecture](ARCHITECTURE.md) maps the workspace layers, dependency direction, static boundary invariants, runtime sequence flows and verification gates.
- [Type breakdown](TYPE-BREAKDOWN.md) details core domain data types, pure UI state machines, execution pipelines, side-effect boundaries and error recovery paths.
- [Architecture decision records](docs/adr/INDEX.md) document hard-to-reverse technical decisions and their trade-offs.

## Related repository documentation

- [Project README](../README.md) covers product overview, setup and `./pilot` build and test workflows.
- [Editor crate README](../crates/editor/README.md) documents the pure zero-dependency document model API and checks.
- [Vendored GPUI patch series](../patches/quiet-md/README.md) explains the pinned GPUI base, Metal post-process shader patches and patch verification workflow.

## Historical archives

These subdirectories preserve earlier project milestones for reference and are not live architecture guides:

- `archive/` contains retired root planning, handoff and verification notes (`HANDOFF.md`, `PLAN.md` and `VERIFICATION.md`).
- `rewrite/` contains original parity specifications, slice contracts and review logs from the native Rust rewrite.

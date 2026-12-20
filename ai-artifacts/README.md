---
description: Navigation index for Thoughtbox build instructions, domain language, system architecture, type reference and decision records.
---

# Thoughtbox knowledge base

This directory holds maintainer-focused architecture documentation for Thoughtbox. Every document reflects the current implementation at the crate, subsystem and canonical type level so references stay accurate as individual files evolve.

## Core documentation

- [Building from source](BUILDING.md) covers prerequisites, `./setup`, `./pilot doctor`, packaging `Thoughtbox.app` with `./scripts/install-app.sh` and debug builds.
- [Domain context glossary](CONTEXT.md) defines canonical Thoughtbox concepts, distinguishes easily confused terms and includes a conceptual domain model diagram.
- [System architecture](ARCHITECTURE.md) maps the workspace layers, dependency direction, static boundary invariants, runtime sequence flows and verification gates.
- [Type breakdown](TYPE-BREAKDOWN.md) details core domain data types, pure UI state machines, execution pipelines, side-effect boundaries and error recovery paths.
- [Architecture decision records](docs/adr/INDEX.md) document hard-to-reverse technical decisions and their trade-offs.

## Related repository documentation

- [Project README](../README.md) covers the product overview, prebuilt macOS install, CLI review workflow and `./pilot` check and test gates.
- [Editor crate README](../crates/editor/README.md) documents the pure zero-dependency document model API and checks.
- [Vendored GPUI patch series](../patches/quiet-md/README.md) explains the pinned GPUI base, Metal post-process shader patches and patch verification workflow.

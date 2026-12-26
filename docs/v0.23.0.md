# Kardyn v0.23.0

## Highlights

- **Standalone `third-person-3d` starter template.** `kardyn init <dir> --template third-person-3d` scaffolds a complete 3D third-person action project built on Beacon 03 (`scene.toml`, `script.ts`, `abilities.ts`, `equipment.ts`, `assets/courier.glb`, five deterministic replays, `README.md`, `tsconfig.json`, `sdk/kardyn.d.ts`, `AGENTS.md`, `.mcp.json`, and bundled skills). Defaults to 3D mode, rejects `--mode 2d`, protects existing files unless `--force` is passed, and includes gameplay outcome assertions under `world.isTest` so broken combat fails headless tests instead of silently passing determinism.
- **Compact entity-filtered MCP and CLI inspection.** MCP `inspect` and `step` accept optional `entities`, `tags`, `compact`, and `replay` arguments (and MCP `capture` accepts optional `replay`), trimming 79-entity 3D snapshots down to focused actor transforms, combat state, animations, lights, HUD, collisions, and audio events. CLI `kardyn inspect` supports matching `--entity`, `--tag`, and `--compact` flags.
- **Updated MCP testing skill.** `skills/kardyn-mcp-testing/SKILL.md` documents filtered inspection and replay-backed MCP stepping and capture for 3D projects.

## Guides and checks

- [v0.22.0 release notes](v0.22.0.md)
- [Combat and melee](combat.md)
- [Abilities and status effects](abilities.md)
- [Inventory and equipment](inventory.md)

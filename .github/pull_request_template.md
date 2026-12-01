## Summary / 变更概述

<!-- Describe what this PR changes and why. / 简述本次改动的内容与动机。 -->

- Fixes # / Closes # (if applicable)

## Type of change / 变更类型

- [ ] Feature / 新功能
- [ ] Bug fix / 缺陷修复
- [ ] Performance / 性能优化
- [ ] Refactor / 重构
- [ ] Docs / 文档与社区模板
- [ ] CI / 构建与测试

## Testing / 验证方式

<!-- Describe how you verified the change locally. / 说明本地如何验证本次改动。 -->

- [ ] Rust: `cargo test --workspace` & `cargo clippy --workspace` (as relevant)
- [ ] Web: `pnpm --dir web test` & `pnpm --dir web build` (as relevant)
- [ ] AI worker: `uv run pytest` in `ai-worker/` (as relevant)
- [ ] Manual verification / UI screenshots attached (if UI changed)

## Checklist / 提交前检查

- [ ] Follows local-first & privacy-first principles (no silent network calls; originals remain read-only) / 遵循本地优先与隐私安全原则（无静默联网、不修改原图）
- [ ] Bilingual UI strings (`zh-CN` & `en`) stay in sync if user-facing text changed / 若涉及界面文案，已同步中英文 i18n
- [ ] Relevant docs / API contracts / `CHANGELOG.md` updated if behaviour changed / 行为变更已同步相关文档与契约

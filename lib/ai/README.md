# Ahsare AI package

The model, reverse pass, optimizer, tokenizer and prediction rules are Ahsare source. Copy this directory as a unit or depend on it from a checkout. For a project two levels below the repository root, add this entry to its `ahsare.toml`.

```toml
[dependencies]
ai = { path = "../../lib/ai", version = "0.1" }
```

A complete training step with a five-symbol vocabulary takes three input IDs and the expected next IDs. Zero marks a document boundary.

```text
import "@ai"

fn main():
    let net = decoder(5,8,789)
    let pair = language_grad(net,[0,1,2],[1,2,0],3)
    let update = adamw(net,clipped(pair[1],1.0),zero_state(net),0.001,0.01)
    let scores = logits_for(update[0],[0,1,2])
    print(pair[0],cross_entropy(scores,[1,2,0],3)[0])
```

Run it with `ahsare run --interp --no-return-value file.ahs`. Keep both `update[0]` (weights) and `update[1]` (optimizer state) for the next step.

| Import | Entry points |
|---|---|
| `@ai` | `decoder_shapes`, `decoder`, `language_grad`, `logits_for`, `cached_step`, `complete_text` |
| `@ai/tensor`, `@ai/autodiff` | `dims`, `named_mm`, `tape`, `reverse_tape` |
| `@ai/optim` | `zero_state`, `clipped`, `learning_rate`, `adamw` |
| `@ai/session` | `plan_training`, `start_session`, `train_steps`, `write_session`, `read_session` |
| `@ai/adapt` | `frozen_features`, `projection_grad`, `adapt_head`, `checked_head` for [output-layer updates](../../docs/AI_ADAPT_TR.md) |
| `@ai/intent`, `@ai/intent_model` | `intent_parse`, `intent_plan`, `intent_train` for [English and Turkish edits](../../examples/ai/intent/README.md) · [Türkçe](../../examples/ai/intent/README_TR.md) |
| `@ai/structured` | `order_fit`, `order_load`, `structured_code`, `threshold_goal` for [ordered arguments, conditions, lists and edit proposals](../../docs/AI_ORDER_TR.md) |
| `@ai/codegen` | `code_fit`, `code_load`, `code_candidates` for [small integer functions](../../examples/ai/code/README.md) |
| `@ai/model_io` | `provenance`, `load_decoder` for the older fixed-width format |
| `@ai/baselines` | `bigram_table`, `bigram_loss`, `mix_next`, `compare_predictors` |

This experimental package uses a local path. It ships with the source tree. The standalone command line requires the package files to resolve the imports. The interpreter defaults to f64 CPU products. `--gpu-matmul` requests f32 products on an integrated or discrete adapter. The caller still owns file access and checkpoint storage. Use trusted data and checkpoints. See the [examples](../../examples/ai/README.md) and [training and portability measurements](../../docs/AI_SCALE_TR.md).

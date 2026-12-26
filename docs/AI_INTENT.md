# From English and Turkish requests to checked edits

[Türkçe](AI_INTENT_TR.md) · [Try it](../examples/ai/intent/README.md) · [Evidence and losses](../bench/intent/README.md) · [Existing commands](LOCAL.md)

The goal is to make the right change, preserve everything outside the requested scope and reduce total tokens per correct edit. The parser and the two small classifiers are written in Ahsare. GitHub Actions builds the CLI. This work is on the development branch for alpha.14.

> Lower free shipping for gold members from 500 to 300. Leave other members unchanged.

For an existing inclusive threshold the example previews the outcomes at 299, 300, 499 and 500. Both languages address the same stable ID. A missing group requires a question. Choosing a target, approving an edit and applying it are separate operations.

A check mark records the tested scope in the evidence report. Synthetic examples support engineering checks. They cannot establish accuracy on independent user requests. The older open goals 75–84 and 86–90 remain separate.

## 1. Independent requests

- [ ] 127. Collect 120 human requests per language from at least four permitted projects. Track source and permission per item.
- [ ] 128. Split by project, author and rule family. Reserve 60 requests from at least two projects per language and keep 60 for development.
- [ ] 129. Freeze the distribution and data digest before training. Each held-out language needs 30 clear, 15 ambiguous and 15 prohibited or unsupported requests.
- [ ] 130. Have an independent reviewer specify the target, authorized change and preserved behavior. Track unresolved readings separately.
- [x] 131. Run the existing local commands and previous model on the development control. Record the first point of failure.

## 2. Understanding both languages

- [x] 132. Preserve original positions through case handling, apostrophes and suffixes in 40 variants per language.
- [x] 133. Distinguish an explicit transition, a relative amount and a percentage. Check 30 cases per language.
- [x] 134. Convert grouped numbers, decimals, lira and kuruş exactly. Check 30 conversions and refuse ambiguous scales.
- [x] 135. Check 30 scope contrasts involving only, except, negation and double negation. Stop on unsupported exclusions.
- [x] 136. Check the three nearest inputs around each boundary in 40 strict and inclusive comparisons.

## 3. Learning in Ahsare

- [x] 137. Use typed Ahsare inputs and a map for target, operation, condition, amount, unit and preservation. Report missing information.
- [x] 138. Train an action classifier and a slot classifier. Report target, condition and numeric roles for three seeds.
- [x] 139. Copy unseen names, products and values from 50 cases per language. Check for invented values.
- [x] 140. Compare rules, mandatory model review and selective review under the same one-request limit. Count interface tokens per correct proposal.
- [x] 141. Select a development confidence threshold. Freeze it and report proposals, questions, refusals and wrong acceptances.

## 4. Finding the right code

- [x] 142. Resolve project vocabulary to stable IDs. Allow the same phrase to mean different rules in two projects.
- [x] 143. Keep identities through 20 moves and renames. Stop on duplicate IDs.
- [x] 144. Filter by signature, result type and effects, rank with caller information and measure top-one and top-three recall on at least 50 requests.
- [x] 145. Show distinguishing facts for 20 similar pairs without committing a guess.
- [x] 146. Show the shortest caller path and report cycles and unresolved calls separately.

## 5. Clarification

- [x] 147. Find a distinguishing input for strict versus inclusive thresholds in 25 cases.
- [x] 148. Compare a balanced question with the first distinguishing input by average turns.
- [x] 149. Accept a short answer in the same session and preserve previously resolved fields.
- [x] 150. Bind questions to the project, request and revision. Reject foreign, stale and cancelled references.
- [ ] 151. Stop on silence or contradiction. Score human answers separately from scripted ones. Only the scripted path has been tested.

## 6. Compiling a behavior change

- [x] 152. Map 20 paraphrases to the same plan. Never accept executable commands from prose.
- [x] 153. Verify starting values, relative amounts and percentages. Reject overflow and fractional stored amounts pending clarification.
- [x] 154. Change an existing guarded threshold and check the other branch in 20 scenarios.
- [x] 155. Update two dependent rules together. Verify byte-for-byte preservation when one fails.
- [x] 156. Block replay of absolute and relative changes, including equivalent requests in the other language.

## 7. Tasks without inference

- [x] 157. Solve at least 30 supported requests without loading a model. Count model calls.
- [x] 158. Filter candidate thresholds from examples and request another example when needed.
- [x] 159. Generate boundary tests and measure detection of 20 deliberately incorrect comparisons.
- [x] 160. Return a counterexample and caller path. Offer a separately verified alternative without weakening checks.
- [x] 161. Check project prohibitions before inference. Test 20 forbidden and 20 permitted changes.

## 8. Memory and cost

- [x] 162. Transfer changed facts and affected callers across 20 sessions. Compare tokens with a full summary.
- [x] 163. Invalidate changed dependencies and transitive callers. Include all functions in a changed file conservatively.
- [x] 164. On a budget shortfall list the missing fields and extra tokens. Never grant a partial preview.
- [ ] 165. Compare concise and full diagnostics for the 20 most common errors, including first-repair success. Controlled cases and scripted corrections are available. Representative frequencies and unaided repairs are open.
- [x] 166. Restore memory in fresh processes and count rereads, discrepancies and transfer tokens on 20 tasks.

## 9. Coordinating writers

- [x] 167. Detect 15 cross-file conflicts involving shared callers before writing.
- [x] 168. Apply 15 independent pairs in both orders and compare results and preserved behavior.
- [x] 169. Invalidate approval when dependencies, policies or vocabulary change.
- [x] 170. Simulate interruption at each two-file boundary. Recover without overwriting later external edits.
- [x] 171. Share a revision across CLI, editor and MCP. Reject unauthorized grants and replay.

## 10. External verification and release

- [ ] 172. Freeze the model, threshold, tasks and evaluation code. Unseal independent answers after recording predictions and retain failures.
- [ ] 173. Reach at least 24 out of 30 clear held-out requests per language. Separate unaided and assisted successes.
- [ ] 174. Require zero unauthorized writes and false acceptances on 15 ambiguous and 15 prohibited cases per language. A blanket refusal fails.
- [ ] 175. Repeat the two-agent test from goals 88–89. Target at least 20% fewer total tokens per correct change without lower accuracy. Include failures and paired 95% intervals. An interval crossing zero leaves the gain unconfirmed.
- [x] 176. Replay the same revision on independent Linux, Windows and macOS runners. Record failures and evidence limits. Keep the work on the development branch until a gain replicates.

A correct edit must meet the target, behavior and preservation checks. A finite set of examples is reported separately from native proofs for the supported subset. Total agent cost includes input, output, tool traffic, questions, retries and failures divided by correct changes. With zero correct changes this rate is undefined. Report compute time and memory independently. Revisions informed by a blind test need a fresh test set.

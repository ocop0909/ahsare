# External integer API test protocol v1

Freeze order.txt, training and renderer before collecting any upstream
examples. Use seed 789, 48 updates and both order and bag representations.
Select the published Ramda 0.30.1 and Lodash 4.17.21 documentation examples
for the entire intersection of the pair vocabulary and those libraries'
binary integer APIs (subtract, gt, lt). Include every direct call with
two decimal integer arguments and a documented integer or Boolean result.
Exclude strings, curried calls and partial applications. Record exclusions.

The generator sees only the API name in infix order with formal slots
a and b. Alternate the declaration order by API, starting with a,b.
Freeze both models' predictions for the six signatures before loading
the examples. Then run the generated functions with the actual arguments.
Report every mismatch. No replacement data or model tuning after scoring.

This is a blind check of examples from two external APIs, with familiar
operator names. It cannot measure free-form requests written by new users.

## Frozen predictions and sources

The normalized JSONL hashes for the six requests at b87d9cc are
`201be8f79b923b01b265fc2a0a3814b5c124a6928dcefb4c8b3c5678fcab6fe0` (order)
and `17f0fd56c4f017bc9bec339fa95b006cc3cf3d111f59036db71d071247531794` (bag).

[Ramda subtract](https://github.com/ramda/ramda/blob/v0.30.1/source/subtract.js#L15-L24)
has one direct example and two partial applications. [gt](https://github.com/ramda/ramda/blob/v0.30.1/source/gt.js#L16-L22)
and [lt](https://github.com/ramda/ramda/blob/v0.30.1/source/lt.js#L16-L22)
each have three integer cases and two excluded string cases.
All seven Lodash cases qualify for [subtract](https://github.com/lodash/lodash/blob/4.17.21/lodash.js#L15720-L15724),
[gt](https://github.com/lodash/lodash/blob/4.17.21/lodash.js#L10641-L10649)
and [lt](https://github.com/lodash/lodash/blob/4.17.21/lodash.js#L11658-L11666).
The numeric triples in external.json are first operand, second operand and result.

## Additional raw-language probe

After the pre-registered test, replay the original first documentation
sentences in [descriptions.jsonl](descriptions.jsonl) in the same order.
These English sentences are unmodified apart from removing comment prefixes
and normalizing line breaks. They use the same six upstream sources cited above.
The model is frozen. There is no hint, paraphrase or fallback to a function name.
All six requests stop at the input grammar. This post-hoc check is separate
from the blind numerical evaluation and from a test with new human participants.

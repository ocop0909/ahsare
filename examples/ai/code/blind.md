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

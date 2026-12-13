# Port a log counter

`main.js` (in this directory) reads `access.log` and prints how many `GET` and `POST` requests each path got per status, then a total. Write the same program in the language you are given: for every `access.log` it must print exactly what `main.js` prints (as run with `node main.js`). Node is not installed here; read the JavaScript carefully.

For the `access.log` given here the output is:

```
/a 200 2
/a 404 1
/b 200 1
total 4
```

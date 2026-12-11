const data = JSON.parse(
  '{"users":[{"name":"Ali","age":30},{"name":"Ayse","age":25}]}',
);
const users = data.users;
for (const user of users) {
  console.log(user.name);
}
const average = Math.floor(
  users.reduce((sum, user) => sum + user.age, 0) / users.length,
);
console.log(JSON.stringify({ average_age: average, count: users.length }));

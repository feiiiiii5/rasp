setTimeout(() => {
  run();
}, delay(session.retries++));
setTimeout(() => {
  run();
}, session.retries++);
setTimeout(() => {
  run();
}, delay(++sessions[id]));
setTimeout(() => {
  run();
}, delay(session!.retries!++));
setTimeout(
  () => {
    run();
  },
  delay((session as Session).retries++),
);

page

  .click("a")
  .pause(1000).wait({ a: 1 });
page
  // c

  .click("a")
  .pause(1000).wait({ a: 1 });
page
  .url("path")
  .reload() // once more

  .waitForElement("button")

  .click("panel")
  /* c */

  .click("panel");

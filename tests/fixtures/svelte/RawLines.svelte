<script>
  /*
    kept as written
  */
  /**
   * Indented with the code.
   */
  let note = `first
    second`;
</script>

<p>{note}</p>

<style>
  .card,  /* card */
    .panel {
    color: red;
  }
  /*
    .old {}
  */
  :is( /* button */
      button, /* p after h1 */
      h1 + p
      ) {
    color: blue;
  }
</style>

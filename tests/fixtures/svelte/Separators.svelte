<script>
  let count = 0;
  let items = [];
  const increment = () => (count += 1);
</script>

<button aria-label="Increment the counter, which stops at ten" disabled={count >= 10} on:click={increment}>clicked {count} {count === 1 ? "time" : "times"}</button>
<div aria-label="Increment the counter, which stops at ten" disabled={count >= 10}><b>bold</b> {count}</div>
<div aria-label="Increment the counter, which stops at ten" disabled={count >= 10}>{count} <b>bold</b></div>
<div aria-label="Increment the counter, which stops at ten" disabled={count >= 10}>{count} <!-- note --> {items.length}</div>
<span aria-label="Increment the counter, which stops at ten" disabled={count >= 10} on:click={increment}>{count}{items.length}</span>
<span>{count} {items.length}</span>
<p>{#if count}many{/if} {count}</p>
<p>{@html "<i>x</i>"} {count}</p>
<p>before {#key count}keyed{/key} after</p>
<ul>
  <li>{#if count}{count} {items.length}{/if} {count}</li>
</ul>
<div>{#await Promise.resolve(1)}wait{:then v}{v}{/await}</div>
<footer>
  {#each items as item}<span class="tag">#{item}</span> {/each}
  <span>{items.length} items</span> <em>{count > 20 ? "a long count" : "short"}</em>
</footer>
{count} {items.length}
{#if count}top{/if} {count}

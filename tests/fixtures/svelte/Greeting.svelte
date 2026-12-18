<script>
	let { name = '世界', items = ['りんご', 'みかん', 'ぶどう'], children } = $props();
	let count = $state(0);
</script>

{#snippet row(item, index)}
	<li data-index={index}>{index + 1}. {item} · 🍎</li>
{/snippet}

<h1>こんにちは、{name}さん! Ünïcödé façade 👋</h1>
<button onclick={() => count++} disabled={count >= 10} aria-label="Increment the counter, which stops at ten">clicked {count} {count === 1 ? 'time' : 'times'}</button>
<ul>
	{#each items as item, index}
		{@const label = item.toUpperCase()}
		{@render row(label, index)}
	{/each}
</ul>
{@html '<em>raw</em>'}
{@render children?.()}

<style>
	h1 { color: rebeccapurple; }
	button:disabled { opacity: 0.4; }
</style>

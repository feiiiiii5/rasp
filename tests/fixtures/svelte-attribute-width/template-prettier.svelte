<script>
	let a = `one
		two ${
			first === second
				? 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'
				: 'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb'
		} three
`;
</script>

<div>
	<section>
		<button
			class={`px-0.5 md:px-2.5 py-1 min-w-fit rounded-xl flex-1 md:flex-none flex text-left transition
			${
				tab === 'general'
					? ($settings?.highContrastMode ?? false)
						? 'dark:bg-gray-800 bg-gray-200'
						: ''
					: 'hover:text-white dark:hover:text-white'
			}`}
			title={`flat ${
				tab === 'general'
					? 'dark:bg-gray-800 bg-gray-200'
					: 'hover:text-white dark:hover:text-white'
			} text`}
			style={`
${tab === 'general' ? 'dark:bg-gray-800 bg-gray-200' : 'hover:text-white dark:hover:text-white'}
  end ${tab ? { a: 1, b: [1, 2] } : null} tail
`}
			on:click={() => {
				run(`x
    ${tab === 'general' ? 'dark:bg-gray-800 bg-gray-200' : 'hover:text-white dark:hover:text-white'}`);
			}}
		></button>
	</section>
</div>

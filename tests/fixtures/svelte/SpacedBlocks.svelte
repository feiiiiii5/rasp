{  @html "<b>bold</b>"   }

{     #if ready && {

}.x === 34    }
  yes
{    :else if later  }
  later
{/if}

{     #await load()    }
  {   @const x = 43   }
  {x}
{    :then value  }
  {value}
{ :catch error}
  {error}
{/await}

{ #each items as item}
  {item}
{ :else}
  none
{/each}

{ #key id}
  {id}
{/key}

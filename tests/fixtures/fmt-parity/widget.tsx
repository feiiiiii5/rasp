import React,{useState,useEffect} from 'react'

type Props={title:string,items:{id:number,label:string,done?:boolean}[],onToggle:(id:number)=>void}

export function TodoList({title,items,onToggle}:Props){
  const [filter,setFilter]=useState<'all'|'open'|'done'>('all')
  useEffect(()=>{document.title=`${title} (${items.length})`},[title,items.length])
  const visible=items.filter(item=>filter==='all'?true:filter==='done'?item.done:!item.done)
  return <section className="todo-list" aria-label={title}>
    <h2>{title}</h2>
    <nav>{(['all','open','done'] as const).map(f=><button key={f} className={f===filter?'active':undefined} onClick={()=>setFilter(f)}>{f}</button>)}</nav>
    {visible.length===0?<p className="empty">Nothing here</p>:<ul>{visible.map(item=><li key={item.id}><label><input type="checkbox" checked={!!item.done} onChange={()=>onToggle(item.id)}/>{item.label}</label></li>)}</ul>}
  </section>
}

'use strict'
const DEFAULTS={retries:3,delay:250,factor:2}

function sleep(ms){return new Promise(resolve=>setTimeout(resolve,ms))}

async function retry(fn,options={}){
  const {retries,delay,factor}={...DEFAULTS,...options}
  let attempt=0,wait=delay
  while(true){
    try{return await fn(attempt)}
    catch(err){if(++attempt>retries)throw err;await sleep(wait);wait*=factor}
  }
}

module.exports={retry,sleep,chunk:(list,size)=>list.reduce((acc,item,i)=>(i%size?acc[acc.length-1].push(item):acc.push([item]),acc),[]),
  longCondition:(a,b,c)=>a&&b||c&&a!==b&&typeof c==='string'&&c.length>10&&c.startsWith('prefix')}

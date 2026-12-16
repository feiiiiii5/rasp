import {readFile} from "node:fs/promises"
import type {Request,Response} from './types'

export interface User {id:string;name:string;email?:string;roles:Array<'admin'|'member'|'viewer'>}

export async function loadUsers(path:string,filter?:(u:User)=>boolean):Promise<User[]>{
  const raw=await readFile(path,'utf8')
  const users:User[]=JSON.parse(raw).map((entry:any)=>({id:String(entry.id),name:entry.name,email:entry.email??undefined,roles:entry.roles||[]}))
  return filter?users.filter(filter):users
}

export class Router{
  private routes=new Map<string,(req:Request)=>Promise<Response>>()
  register(method:'GET'|'POST',path:string,handler:(req:Request)=>Promise<Response>){this.routes.set(`${method} ${path}`,handler);return this}
  async handle(req:Request):Promise<Response>{
    const handler=this.routes.get(`${req.method} ${req.path}`)
    if(!handler){return {status:404,body:'not found'}}
    try{return await handler(req)}catch(error){console.error('handler failed',{path:req.path,error});return {status:500,body:'internal error'}}
  }
}

export const enumLike={Draft:'draft',Published:'published',Archived:'archived'} as const
export type Status=typeof enumLike[keyof typeof enumLike]

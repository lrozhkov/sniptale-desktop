import { object, keys } from './validation.ts';
export type PanelFrameRequest = {
  first:boolean; pixelRatio:number; width:number; height:number; feedbackHeight:number; feedbackAbove:boolean; overlayHeight:number; modal:boolean; left:number; top:number;
};
export type PanelInsets = {left:number; top:number; aboveRoom:number; belowRoom:number; feedbackAbove:boolean; overlayAbove:boolean};
export type PanelGrip = {x:number; y:number};
export interface PanelFrameClient {
  layout(request:PanelFrameRequest):Promise<PanelInsets>;
  drag(request:PanelFrameRequest, grip:PanelGrip):Promise<PanelInsets>;
}
export function parsePanelInsets(raw:unknown):PanelInsets {
  const value = object(raw); keys(value, ['left','top','aboveRoom','belowRoom','feedbackAbove','overlayAbove']);
  const room = (n:unknown):n is number => typeof n === 'number' && n >= 0 && n <= 520;
  if (typeof value.left !== 'number' || !Number.isFinite(value.left) || value.left < 0 || value.left > 768 ||
      !room(value.aboveRoom) || !room(value.belowRoom) ||
      typeof value.top !== 'number' || !Number.isFinite(value.top) || value.top < 0 || value.top > 1040 ||
      typeof value.overlayAbove !== 'boolean' ||
      typeof value.feedbackAbove !== 'boolean') throw new Error('Invalid panel frame response');
  return {left:value.left, top:value.top, aboveRoom:value.aboveRoom, belowRoom:value.belowRoom,
    feedbackAbove:value.feedbackAbove, overlayAbove:value.overlayAbove};
}

// Accessibility adapters use different names for the same secure controls.
// Test before filtering, so a query cannot turn a hidden field into a photo.
const privateRole=/^(?:ax)?(?:protected|secure[ _-]?text(?:[ _-]?field)?|password(?:[ _-]?(?:field|text|box))?)$/i;
const inputRole=/^(?:ax)?(?:text[ _-]?field|edit|textbox|input)$/i;
const credentials=/\b(?:pass(?:word|phrase|code)s?|verification[ _-]?code|security[ _-]?code|one[ _-]?time[ _-]?(?:code|password)|(?:2fa|mfa|auth(?:entication)?)[ _-]?code|otp|pin|\d+[ -]?digits?[ _-]?codes?|(?:six|four|eight)[ -]?digits?|(?:sms|text|email|login|sign[ _-]?in|confirmation|access|recovery|backup|two[ _-]?factor|2[ _-]?step)[ _-]?codes?|two[ _-]?factor|cvv|cvc|card[ _-]?number|(?:api|access|auth|secret)[ _-]?(?:key|token)s?|secret)\b/i;

export function privateSearch(value:unknown):boolean{
  return typeof value==='string' && (credentials.test(value) || privateRole.test(value.trim()) || /^(?:(?:enter|type|your|the)\s+)*code\s*[:*]?$/i.test(value.trim()));
}

export function privateControl(n:Record<string,unknown>):boolean{
  return n.is_password===true || n.is_secure===true ||
    [n.role,n.subrole,n.sub_role].some(role=>typeof role==='string' && privateRole.test(role)) ||
    (Array.isArray(n.states) && n.states.some(s=>typeof s==='string' && /^(protected|password|secure)$/i.test(s))) ||
    (typeof n.role==='string' && inputRole.test(n.role) && privateSearch(n.name));
}

export const ownerHint='Let the owner take control for private input. Do not capture or type credentials.';

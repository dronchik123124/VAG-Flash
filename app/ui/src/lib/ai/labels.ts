import { m } from '#lib/paraglide/messages.js';

export function modelLabel(model: string): string {
  switch (model) {
    case 'claude-haiku-5-5':
      return m['ai.model_haiku']();
    case 'claude-sonnet-5-6':
      return m['ai.model_sonnet']();
    case 'claude-opus-5-6':
      return m['ai.model_opus']();
    default:
      return model;
  }
}

/** What the assistant is doing, in the user's words. */
export function toolLabel(name: string): string {
  switch (name) {
    case 'list_cars':
      return m['agent.tool_list_cars']();
    case 'get_car':
      return m['agent.tool_get_car']();
    case 'decode_train':
      return m['agent.tool_decode_train']();
    case 'plan_recipe':
      return m['agent.tool_plan_recipe']();
    case 'list_firmware':
      return m['agent.tool_list_firmware']();
    case 'browse_catalog':
      return m['agent.tool_browse_catalog']();
    case 'search_help':
      return m['agent.tool_search_help']();
    case 'read_guide':
      return m['agent.tool_read_guide']();
    case 'list_jobs':
    case 'get_job':
      return m['agent.tool_jobs']();
    case 'list_drives':
      return m['agent.tool_list_drives']();
    case 'open_page':
      return m['agent.tool_open_page']();
    case 'add_car':
      return m['agent.tool_add_car']();
    case 'update_car':
      return m['agent.tool_update_car']();
    case 'start_job':
      return m['agent.tool_start_job']();
    case 'start_download':
      return m['agent.tool_start_download']();
    case 'web_search':
      return m['agent.tool_web_search']();
    case 'web_fetch':
      return m['agent.tool_web_fetch']();
    default:
      return m['agent.tool_other']();
  }
}

/** Garage fields as the assistant names them. */
export function fieldLabel(field: string): string {
  switch (field) {
    case 'name':
      return m['garage.name']();
    case 'brand':
      return m['garage.brand']();
    case 'model':
      return m['garage.model']();
    case 'year':
      return m['garage.year']();
    case 'train':
      return m['garage.train']();
    case 'mu_version':
      return m['garage.mu_version']();
    case 'hardware_part_number':
      return m['garage.hardware_part_number']();
    case 'hardware_version':
      return m['garage.hardware_version']();
    case 'navigation':
      return m['garage.navigation']();
    case 'map_version':
      return m['garage.map_version']();
    default:
      return field;
  }
}

// Programme de pixels : la couleur interpolee entre les trois sommets.
// s0 masque des primitives   v0 v1 coordonnees barycentriques
	s_mov_b32 m0, s0
	s_nop 0          // GFX9 : un temps entre m0 et l'interpolation, sinon rouge perdu
	v_interp_p1_f32_e32 v2, v0, attr0.x
	v_interp_p2_f32_e32 v2, v1, attr0.x
	v_interp_p1_f32_e32 v3, v0, attr0.y
	v_interp_p2_f32_e32 v3, v1, attr0.y
	v_interp_p1_f32_e32 v4, v0, attr0.z
	v_interp_p2_f32_e32 v4, v1, attr0.z
	v_interp_p1_f32_e32 v5, v0, attr0.w
	v_interp_p2_f32_e32 v5, v1, attr0.w
	exp mrt0 v2, v3, v4, v5 done vm
	s_endpgm

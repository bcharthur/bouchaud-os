// Interpolation bilineaire entiere : `atelier::flou::agrandit`, au bit pres.
//
// s[0:1] source reduite, sans vide entre ses lignes   s[2:3] destination
// s4 octets d'une ligne de la destination   s5 largeur
// s6 largeur reduite   s7 hauteur reduite   s8 f   s9 128 / f
// s10 groupe   s11 rangee   v0 rang dans le groupe
.macro mele d, a, b, t, u, x, y
	// d = (a * (256 - t) + b * t + 128) / 256 par canal ; u = 256 - t.
	v_and_b32_e32 \x, s15, \a
	v_and_b32_e32 \y, s15, \b
	v_mul_lo_u32 \x, \x, \u
	v_mul_lo_u32 \y, \y, \t
	v_add_u32_e32 \x, \x, \y
	v_add_u32_e32 \x, s16, \x
	v_lshrrev_b32_e32 \x, 8, \x
	v_and_b32_e32 \x, s15, \x
	v_bfe_u32 \a, \a, 8, 8
	v_bfe_u32 \b, \b, 8, 8
	v_mul_lo_u32 \a, \a, \u
	v_mul_lo_u32 \b, \b, \t
	v_add_u32_e32 \a, \a, \b
	v_add_u32_e32 \a, 0x80, \a
	v_and_b32_e32 \a, 0xff00, \a
	v_or_b32_e32 \d, \x, \a
.endm
	s_lshl_b32 s10, s10, 6
	v_add_u32_e32 v0, s10, v0
	v_cmp_gt_u32_e32 vcc, s5, v0
	s_and_b64 exec, exec, vcc
	s_cbranch_execz fin
	s_mov_b32 s15, 0x00ff00ff
	s_mov_b32 s16, 0x00800080
	// Les deux lignes de la source, et le poids de la seconde.
	s_lshl_b32 s12, s11, 1
	s_add_i32 s12, s12, 1
	s_sub_i32 s12, s12, s8
	s_max_i32 s12, s12, 0
	s_mul_i32 s12, s12, s9
	s_and_b32 s17, s12, 0xff
	s_lshr_b32 s12, s12, 8
	s_sub_i32 s13, s7, 1
	s_min_u32 s12, s12, s13
	s_add_i32 s14, s12, 1
	s_min_u32 s14, s14, s13
	s_lshl_b32 s13, s6, 2
	s_mul_i32 s12, s12, s13
	s_mul_i32 s14, s14, s13
	s_add_u32 s18, s0, s12
	s_addc_u32 s19, s1, 0
	s_add_u32 s20, s0, s14
	s_addc_u32 s21, s1, 0
	// Les deux colonnes, et le poids de la seconde.
	v_lshlrev_b32_e32 v1, 1, v0
	v_add_u32_e32 v1, 1, v1
	v_subrev_u32_e32 v1, s8, v1
	v_max_i32_e32 v1, 0, v1
	v_mul_lo_u32 v1, v1, s9
	v_lshrrev_b32_e32 v2, 8, v1
	v_and_b32_e32 v1, 0xff, v1
	s_sub_i32 s13, s6, 1
	v_min_u32_e32 v2, s13, v2
	v_add_u32_e32 v3, 1, v2
	v_min_u32_e32 v3, s13, v3
	v_lshlrev_b32_e32 v2, 2, v2
	v_lshlrev_b32_e32 v3, 2, v3
	global_load_dword v4, v2, s[18:19]
	global_load_dword v5, v3, s[18:19]
	global_load_dword v6, v2, s[20:21]
	global_load_dword v7, v3, s[20:21]
	s_waitcnt vmcnt(0)
	v_sub_u32_e32 v8, 0x100, v1
	mele v4, v4, v5, v1, v8, v9, v10
	mele v6, v6, v7, v1, v8, v9, v10
	v_mov_b32_e32 v1, s17
	v_sub_u32_e32 v8, 0x100, v1
	mele v4, v4, v6, v1, v8, v9, v10
	s_mul_i32 s12, s11, s4
	s_add_u32 s2, s2, s12
	s_addc_u32 s3, s3, 0
	v_lshlrev_b32_e32 v0, 2, v0
	global_store_dword v0, v4, s[2:3]
fin:
	s_endpgm

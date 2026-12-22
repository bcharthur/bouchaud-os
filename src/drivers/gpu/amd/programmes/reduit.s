// Moyenne par blocs de f x f : `atelier::flou::reduit`, au bit pres.
//
// s[0:1] source   s[2:3] destination, sans vide entre ses lignes
// s4 octets d'une ligne de la source   s5 largeur   s6 hauteur
// s7 largeur reduite   s8 f   s9 groupe   s10 rangee   v0 rang dans le groupe
.macro divise q, a, n, nf, t
	// q = a / n ; l'inverse en virgule flottante se trompe d'une unite au plus.
	v_cvt_f32_u32_e32 \q, \a
	v_mul_f32_e32 \q, \q, \nf
	v_cvt_u32_f32_e32 \q, \q
	v_mul_lo_u32 \t, \q, \n
	v_sub_u32_e32 \t, \a, \t
	v_cmp_gt_i32_e32 vcc, 0, \t
	v_subbrev_co_u32_e32 \q, vcc, 0, \q, vcc
	v_cmp_ge_i32_e32 vcc, \t, \n
	v_addc_co_u32_e32 \q, vcc, 0, \q, vcc
.endm
	s_lshl_b32 s9, s9, 6
	v_add_u32_e32 v0, s9, v0
	v_cmp_gt_u32_e32 vcc, s7, v0
	s_and_b64 exec, exec, vcc
	s_cbranch_execz fin
	// Le bloc s'arrete au bord de la source.
	v_mul_lo_u32 v1, v0, s8
	v_add_u32_e32 v2, s8, v1
	v_min_u32_e32 v2, s5, v2
	v_sub_u32_e32 v2, v2, v1
	s_mul_i32 s11, s10, s8
	s_add_i32 s12, s11, s8
	s_min_u32 s12, s12, s6
	s_sub_i32 s12, s12, s11
	v_mul_lo_u32 v9, v2, s12
	s_mul_i32 s11, s11, s4
	s_add_u32 s0, s0, s11
	s_addc_u32 s1, s1, 0
	s_mov_b32 s15, 0x00ff00ff
	v_mov_b32_e32 v5, 0
	v_mov_b32_e32 v6, 0
ligne:
	s_mov_b32 s13, 0
colonne:
	v_add_u32_e32 v3, s13, v1
	v_cmp_gt_u32_e32 vcc, s5, v3
	v_cndmask_b32_e32 v3, 0, v3, vcc
	v_lshlrev_b32_e32 v3, 2, v3
	global_load_dword v4, v3, s[0:1]
	s_waitcnt vmcnt(0)
	v_cndmask_b32_e32 v4, 0, v4, vcc
	v_and_b32_e32 v3, s15, v4
	v_add_u32_e32 v5, v5, v3
	v_bfe_u32 v3, v4, 8, 8
	v_add_u32_e32 v6, v6, v3
	s_add_i32 s13, s13, 1
	s_cmp_lt_u32 s13, s8
	s_cbranch_scc1 colonne
	s_add_u32 s0, s0, s4
	s_addc_u32 s1, s1, 0
	s_sub_i32 s12, s12, 1
	s_cmp_gt_i32 s12, 0
	s_cbranch_scc1 ligne
	// Moyenne arrondie de chaque canal.
	v_lshrrev_b32_e32 v7, 1, v9
	v_lshrrev_b32_e32 v2, 16, v5
	v_and_b32_e32 v3, 0xffff, v5
	v_add_u32_e32 v2, v2, v7
	v_add_u32_e32 v3, v3, v7
	v_add_u32_e32 v4, v6, v7
	v_cvt_f32_u32_e32 v8, v9
	v_rcp_f32_e32 v8, v8
	divise v5, v2, v9, v8, v10
	divise v6, v3, v9, v8, v10
	divise v7, v4, v9, v8, v10
	v_lshl_or_b32 v5, v5, 16, v6
	v_lshl_or_b32 v5, v7, 8, v5
	s_mul_i32 s11, s10, s7
	v_add_u32_e32 v0, s11, v0
	v_lshlrev_b32_e32 v0, 2, v0
	global_store_dword v0, v5, s[2:3]
fin:
	s_endpgm

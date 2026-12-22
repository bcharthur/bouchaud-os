// Remplit ou melange un rectangle : la formule de `display::pixels::melange`,
// au bit pres. Opacite 255 : remplissage. Un groupe = 64 pixels d'une ligne.
//
//   llvm-mc -arch=amdgcn -mcpu=gfx90c -filetype=obj fondu.s | llvm-objcopy -O binary -j .text - fondu.bin
//   (tools/gpu/assemble.sh fait et verifie les deux)
//
// s[0:1] destination   s2 octets par ligne   s3 largeur
// s4 (rgb & ff00ff) * a   s5 (rgb >> 8 & ff) * a   s6 255 - a
// s7 groupe x   s8 groupe y   v0 rang dans le groupe
	s_lshl_b32 s7, s7, 6
	v_add_u32_e32 v0, s7, v0
	v_cmp_gt_u32_e32 vcc, s3, v0
	s_and_b64 exec, exec, vcc
	s_cbranch_execz fin
	s_mul_i32 s9, s8, s2
	s_add_u32 s0, s0, s9
	s_addc_u32 s1, s1, 0
	v_lshlrev_b32_e32 v0, 2, v0
	s_mov_b32 s10, 0x00ff00ff
	s_mov_b32 s11, 0x00010001
	global_load_dword v1, v0, s[0:1]
	s_waitcnt vmcnt(0)
	v_and_b32_e32 v2, s10, v1
	v_mul_lo_u32 v2, v2, s6
	v_add_u32_e32 v2, s4, v2
	v_bfe_u32 v3, v1, 8, 8
	v_mul_u32_u24_e32 v3, s6, v3
	v_add_u32_e32 v3, s5, v3
	v_lshrrev_b32_e32 v4, 8, v2
	v_and_b32_e32 v4, s10, v4
	v_add3_u32 v2, v2, v4, s11
	v_lshrrev_b32_e32 v2, 8, v2
	v_and_b32_e32 v2, s10, v2
	v_lshrrev_b32_e32 v4, 8, v3
	v_add3_u32 v3, v3, v4, 1
	v_and_b32_e32 v3, 0xff00, v3
	v_or_b32_e32 v2, v2, v3
	global_store_dword v0, v2, s[0:1]
fin:
	s_endpgm

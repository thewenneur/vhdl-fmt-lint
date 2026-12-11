-- Declarations of commonly used Intel (Altera) altera_mf megafunctions,
-- written for vhdl-fmt-lint's name resolution from Intel's public user
-- guides. Ports and the parameters most often set; what is not declared
-- here is not checked. Not for simulation or synthesis: those use the
-- vendor's own library.
library ieee;
use ieee.std_logic_1164.all;

package altera_mf_components is

  component altsyncram
    generic (
      address_aclr_a : string := "NONE";
      address_aclr_b : string := "NONE";
      address_reg_b : string := "CLOCK1";
      byte_size : natural := 8;
      clock_enable_input_a : string := "NORMAL";
      clock_enable_input_b : string := "NORMAL";
      clock_enable_output_a : string := "NORMAL";
      clock_enable_output_b : string := "NORMAL";
      init_file : string := "UNUSED";
      intended_device_family : string := "unused";
      lpm_hint : string := "UNUSED";
      lpm_type : string := "altsyncram";
      numwords_a : natural := 0;
      numwords_b : natural := 0;
      operation_mode : string := "BIDIR_DUAL_PORT";
      outdata_aclr_a : string := "NONE";
      outdata_aclr_b : string := "NONE";
      outdata_reg_a : string := "UNREGISTERED";
      outdata_reg_b : string := "UNREGISTERED";
      power_up_uninitialized : string := "FALSE";
      ram_block_type : string := "AUTO";
      read_during_write_mode_mixed_ports : string := "DONT_CARE";
      read_during_write_mode_port_a : string := "NEW_DATA_NO_NBE_READ";
      read_during_write_mode_port_b : string := "NEW_DATA_NO_NBE_READ";
      width_a : natural := 1;
      width_b : natural := 1;
      width_byteena_a : natural := 1;
      width_byteena_b : natural := 1;
      widthad_a : natural := 1;
      widthad_b : natural := 1;
      wrcontrol_wraddress_reg_b : string := "CLOCK1"
    );
    port (
      aclr0 : in std_logic := '0';
      aclr1 : in std_logic := '0';
      address_a : in std_logic_vector(widthad_a - 1 downto 0);
      address_b : in std_logic_vector(widthad_b - 1 downto 0) := (others => '1');
      addressstall_a : in std_logic := '0';
      addressstall_b : in std_logic := '0';
      byteena_a : in std_logic_vector(width_byteena_a - 1 downto 0) := (others => '1');
      byteena_b : in std_logic_vector(width_byteena_b - 1 downto 0) := (others => '1');
      clock0 : in std_logic := '1';
      clock1 : in std_logic := '1';
      clocken0 : in std_logic := '1';
      clocken1 : in std_logic := '1';
      clocken2 : in std_logic := '1';
      clocken3 : in std_logic := '1';
      data_a : in std_logic_vector(width_a - 1 downto 0) := (others => '1');
      data_b : in std_logic_vector(width_b - 1 downto 0) := (others => '1');
      eccstatus : out std_logic_vector(2 downto 0);
      q_a : out std_logic_vector(width_a - 1 downto 0);
      q_b : out std_logic_vector(width_b - 1 downto 0);
      rden_a : in std_logic := '1';
      rden_b : in std_logic := '1';
      wren_a : in std_logic := '0';
      wren_b : in std_logic := '0'
    );
  end component;

  component scfifo
    generic (
      add_ram_output_register : string := "OFF";
      allow_rwcycle_when_full : string := "OFF";
      almost_empty_value : natural := 0;
      almost_full_value : natural := 0;
      intended_device_family : string := "unused";
      lpm_hint : string := "UNUSED";
      lpm_numwords : natural := 2;
      lpm_showahead : string := "OFF";
      lpm_type : string := "scfifo";
      lpm_width : natural := 1;
      lpm_widthu : natural := 1;
      overflow_checking : string := "ON";
      underflow_checking : string := "ON";
      use_eab : string := "ON"
    );
    port (
      aclr : in std_logic := '0';
      almost_empty : out std_logic;
      almost_full : out std_logic;
      clock : in std_logic;
      data : in std_logic_vector(lpm_width - 1 downto 0);
      empty : out std_logic;
      full : out std_logic;
      q : out std_logic_vector(lpm_width - 1 downto 0);
      rdreq : in std_logic;
      sclr : in std_logic := '0';
      usedw : out std_logic_vector(lpm_widthu - 1 downto 0);
      wrreq : in std_logic
    );
  end component;

  component dcfifo
    generic (
      add_ram_output_register : string := "OFF";
      add_usedw_msb_bit : string := "OFF";
      clocks_are_synchronized : string := "FALSE";
      delay_rdusedw : natural := 1;
      delay_wrusedw : natural := 1;
      intended_device_family : string := "unused";
      lpm_hint : string := "UNUSED";
      lpm_numwords : natural := 2;
      lpm_showahead : string := "OFF";
      lpm_type : string := "dcfifo";
      lpm_width : natural := 1;
      lpm_widthu : natural := 1;
      overflow_checking : string := "ON";
      rdsync_delaypipe : natural := 0;
      read_aclr_synch : string := "OFF";
      underflow_checking : string := "ON";
      use_eab : string := "ON";
      write_aclr_synch : string := "OFF";
      wrsync_delaypipe : natural := 0
    );
    port (
      aclr : in std_logic := '0';
      data : in std_logic_vector(lpm_width - 1 downto 0);
      q : out std_logic_vector(lpm_width - 1 downto 0);
      rdclk : in std_logic;
      rdempty : out std_logic;
      rdfull : out std_logic;
      rdreq : in std_logic;
      rdusedw : out std_logic_vector(lpm_widthu - 1 downto 0);
      wrclk : in std_logic;
      wrempty : out std_logic;
      wrfull : out std_logic;
      wrreq : in std_logic;
      wrusedw : out std_logic_vector(lpm_widthu - 1 downto 0)
    );
  end component;

  component altpll
    generic (
      bandwidth_type : string := "AUTO";
      clk0_divide_by : natural := 1;
      clk0_duty_cycle : natural := 50;
      clk0_multiply_by : natural := 1;
      clk0_phase_shift : string := "0";
      clk1_divide_by : natural := 1;
      clk1_duty_cycle : natural := 50;
      clk1_multiply_by : natural := 1;
      clk1_phase_shift : string := "0";
      clk2_divide_by : natural := 1;
      clk2_duty_cycle : natural := 50;
      clk2_multiply_by : natural := 1;
      clk2_phase_shift : string := "0";
      clk3_divide_by : natural := 1;
      clk3_duty_cycle : natural := 50;
      clk3_multiply_by : natural := 1;
      clk3_phase_shift : string := "0";
      clk4_divide_by : natural := 1;
      clk4_duty_cycle : natural := 50;
      clk4_multiply_by : natural := 1;
      clk4_phase_shift : string := "0";
      compensate_clock : string := "CLK0";
      inclk0_input_frequency : natural := 0;
      intended_device_family : string := "unused";
      lpm_hint : string := "UNUSED";
      lpm_type : string := "altpll";
      operation_mode : string := "NORMAL";
      pll_type : string := "AUTO";
      width_clock : natural := 6;
      width_phasecounterselect : natural := 4
    );
    port (
      areset : in std_logic := '0';
      clk : out std_logic_vector(width_clock - 1 downto 0);
      inclk : in std_logic_vector(1 downto 0) := (others => '0');
      locked : out std_logic;
      pfdena : in std_logic := '1';
      phasecounterselect : in std_logic_vector(width_phasecounterselect - 1 downto 0) := (others => '1');
      phasedone : out std_logic;
      phasestep : in std_logic := '1';
      phaseupdown : in std_logic := '1';
      scanclk : in std_logic := '1'
    );
  end component;

  component altddio_out
    generic (
      extend_oe_disable : string := "OFF";
      intended_device_family : string := "unused";
      invert_output : string := "OFF";
      lpm_hint : string := "UNUSED";
      lpm_type : string := "altddio_out";
      oe_reg : string := "UNUSED";
      power_up_high : string := "OFF";
      width : natural := 1
    );
    port (
      aclr : in std_logic := '0';
      aset : in std_logic := '0';
      datain_h : in std_logic_vector(width - 1 downto 0);
      datain_l : in std_logic_vector(width - 1 downto 0);
      dataout : out std_logic_vector(width - 1 downto 0);
      oe : in std_logic := '1';
      outclocken : in std_logic := '1';
      outclock : in std_logic;
      sclr : in std_logic := '0';
      sset : in std_logic := '0'
    );
  end component;

  component altddio_in
    generic (
      intended_device_family : string := "unused";
      invert_input_clocks : string := "OFF";
      lpm_hint : string := "UNUSED";
      lpm_type : string := "altddio_in";
      power_up_high : string := "OFF";
      width : natural := 1
    );
    port (
      aclr : in std_logic := '0';
      aset : in std_logic := '0';
      datain : in std_logic_vector(width - 1 downto 0);
      dataout_h : out std_logic_vector(width - 1 downto 0);
      dataout_l : out std_logic_vector(width - 1 downto 0);
      inclock : in std_logic;
      inclocken : in std_logic := '1';
      sclr : in std_logic := '0';
      sset : in std_logic := '0'
    );
  end component;

  component altddio_bidir
    generic (
      extend_oe_disable : string := "OFF";
      implement_input_in_lcell : string := "ON";
      intended_device_family : string := "unused";
      invert_output : string := "OFF";
      lpm_hint : string := "UNUSED";
      lpm_type : string := "altddio_bidir";
      oe_reg : string := "UNUSED";
      power_up_high : string := "OFF";
      width : natural := 1
    );
    port (
      aclr : in std_logic := '0';
      aset : in std_logic := '0';
      combout : out std_logic_vector(width - 1 downto 0);
      datain_h : in std_logic_vector(width - 1 downto 0);
      datain_l : in std_logic_vector(width - 1 downto 0);
      dataout_h : out std_logic_vector(width - 1 downto 0);
      dataout_l : out std_logic_vector(width - 1 downto 0);
      dqsundelayedout : out std_logic_vector(width - 1 downto 0);
      inclock : in std_logic := '0';
      inclocken : in std_logic := '1';
      oe : in std_logic := '1';
      oe_out : out std_logic_vector(width - 1 downto 0);
      outclock : in std_logic;
      outclocken : in std_logic := '1';
      padio : inout std_logic_vector(width - 1 downto 0);
      sclr : in std_logic := '0';
      sset : in std_logic := '0'
    );
  end component;

  component altdpram
    generic (
      indata_aclr : string := "ON";
      indata_reg : string := "INCLOCK";
      intended_device_family : string := "unused";
      lpm_file : string := "UNUSED";
      lpm_hint : string := "UNUSED";
      lpm_type : string := "altdpram";
      numwords : natural := 0;
      outdata_aclr : string := "ON";
      outdata_reg : string := "UNREGISTERED";
      ram_block_type : string := "AUTO";
      rdaddress_aclr : string := "ON";
      rdaddress_reg : string := "OUTCLOCK";
      rdcontrol_aclr : string := "ON";
      rdcontrol_reg : string := "OUTCLOCK";
      read_during_write_mode_mixed_ports : string := "DONT_CARE";
      use_eab : string := "ON";
      width : natural := 1;
      width_byteena : natural := 1;
      widthad : natural := 1;
      wraddress_aclr : string := "ON";
      wraddress_reg : string := "INCLOCK";
      wrcontrol_aclr : string := "ON";
      wrcontrol_reg : string := "INCLOCK"
    );
    port (
      aclr : in std_logic := '0';
      byteena : in std_logic_vector(width_byteena - 1 downto 0) := (others => '1');
      data : in std_logic_vector(width - 1 downto 0);
      inclock : in std_logic := '1';
      inclocken : in std_logic := '1';
      outclock : in std_logic := '1';
      outclocken : in std_logic := '1';
      q : out std_logic_vector(width - 1 downto 0);
      rdaddress : in std_logic_vector(widthad - 1 downto 0);
      rdaddressstall : in std_logic := '0';
      rden : in std_logic := '1';
      sclr : in std_logic := '0';
      wraddress : in std_logic_vector(widthad - 1 downto 0);
      wraddressstall : in std_logic := '0';
      wren : in std_logic := '0'
    );
  end component;

  component dcfifo_mixed_widths
    generic (
      add_ram_output_register : string := "OFF";
      add_usedw_msb_bit : string := "OFF";
      clocks_are_synchronized : string := "FALSE";
      delay_rdusedw : natural := 1;
      delay_wrusedw : natural := 1;
      intended_device_family : string := "unused";
      lpm_hint : string := "UNUSED";
      lpm_numwords : natural := 2;
      lpm_showahead : string := "OFF";
      lpm_type : string := "dcfifo_mixed_widths";
      lpm_width : natural := 1;
      lpm_width_r : natural := 1;
      lpm_widthu : natural := 1;
      lpm_widthu_r : natural := 1;
      overflow_checking : string := "ON";
      rdsync_delaypipe : natural := 0;
      read_aclr_synch : string := "OFF";
      underflow_checking : string := "ON";
      use_eab : string := "ON";
      write_aclr_synch : string := "OFF";
      wrsync_delaypipe : natural := 0
    );
    port (
      aclr : in std_logic := '0';
      data : in std_logic_vector(lpm_width - 1 downto 0);
      q : out std_logic_vector(lpm_width_r - 1 downto 0);
      rdclk : in std_logic;
      rdempty : out std_logic;
      rdfull : out std_logic;
      rdreq : in std_logic;
      rdusedw : out std_logic_vector(lpm_widthu_r - 1 downto 0);
      wrclk : in std_logic;
      wrempty : out std_logic;
      wrfull : out std_logic;
      wrreq : in std_logic;
      wrusedw : out std_logic_vector(lpm_widthu - 1 downto 0)
    );
  end component;

  component altshift_taps
    generic (
      intended_device_family : string := "unused";
      lpm_hint : string := "UNUSED";
      lpm_type : string := "altshift_taps";
      number_of_taps : natural := 1;
      power_up_state : string := "CLEARED";
      tap_distance : natural := 1;
      width : natural := 1
    );
    port (
      aclr : in std_logic := '0';
      clken : in std_logic := '1';
      clock : in std_logic;
      sclr : in std_logic := '0';
      shiftin : in std_logic_vector(width - 1 downto 0);
      shiftout : out std_logic_vector(width - 1 downto 0);
      taps : out std_logic_vector(width * number_of_taps - 1 downto 0)
    );
  end component;

  component altmult_add
    generic (
      dedicated_multiplier_circuitry : string := "AUTO";
      input_aclr_a0 : string := "ACLR3";
      input_aclr_a1 : string := "ACLR3";
      input_aclr_a2 : string := "ACLR3";
      input_aclr_a3 : string := "ACLR3";
      input_aclr_b0 : string := "ACLR3";
      input_aclr_b1 : string := "ACLR3";
      input_aclr_b2 : string := "ACLR3";
      input_aclr_b3 : string := "ACLR3";
      input_register_a0 : string := "CLOCK0";
      input_register_a1 : string := "CLOCK0";
      input_register_a2 : string := "CLOCK0";
      input_register_a3 : string := "CLOCK0";
      input_register_b0 : string := "CLOCK0";
      input_register_b1 : string := "CLOCK0";
      input_register_b2 : string := "CLOCK0";
      input_register_b3 : string := "CLOCK0";
      input_source_a0 : string := "DATAA";
      input_source_a1 : string := "DATAA";
      input_source_a2 : string := "DATAA";
      input_source_a3 : string := "DATAA";
      input_source_b0 : string := "DATAB";
      input_source_b1 : string := "DATAB";
      input_source_b2 : string := "DATAB";
      input_source_b3 : string := "DATAB";
      intended_device_family : string := "unused";
      lpm_hint : string := "UNUSED";
      lpm_type : string := "altmult_add";
      multiplier1_direction : string := "ADD";
      multiplier3_direction : string := "ADD";
      multiplier_aclr0 : string := "ACLR3";
      multiplier_aclr1 : string := "ACLR3";
      multiplier_aclr2 : string := "ACLR3";
      multiplier_aclr3 : string := "ACLR3";
      multiplier_register0 : string := "CLOCK0";
      multiplier_register1 : string := "CLOCK0";
      multiplier_register2 : string := "CLOCK0";
      multiplier_register3 : string := "CLOCK0";
      number_of_multipliers : natural := 1;
      output_aclr : string := "ACLR3";
      output_register : string := "CLOCK0";
      port_signa : string := "PORT_CONNECTIVITY";
      port_signb : string := "PORT_CONNECTIVITY";
      representation_a : string := "UNSIGNED";
      representation_b : string := "UNSIGNED";
      signed_aclr_a : string := "ACLR3";
      signed_aclr_b : string := "ACLR3";
      signed_pipeline_aclr_a : string := "ACLR3";
      signed_pipeline_aclr_b : string := "ACLR3";
      signed_pipeline_register_a : string := "CLOCK0";
      signed_pipeline_register_b : string := "CLOCK0";
      signed_register_a : string := "CLOCK0";
      signed_register_b : string := "CLOCK0";
      width_a : natural := 1;
      width_b : natural := 1;
      width_result : natural := 1
    );
    port (
      aclr0 : in std_logic := '0';
      aclr1 : in std_logic := '0';
      aclr2 : in std_logic := '0';
      aclr3 : in std_logic := '0';
      addnsub1 : in std_logic := '1';
      addnsub3 : in std_logic := '1';
      clock0 : in std_logic := '1';
      clock1 : in std_logic := '1';
      clock2 : in std_logic := '1';
      clock3 : in std_logic := '1';
      dataa : in std_logic_vector(width_a * number_of_multipliers - 1 downto 0);
      datab : in std_logic_vector(width_b * number_of_multipliers - 1 downto 0) := (others => '0');
      ena0 : in std_logic := '1';
      ena1 : in std_logic := '1';
      ena2 : in std_logic := '1';
      ena3 : in std_logic := '1';
      result : out std_logic_vector(width_result - 1 downto 0);
      scanouta : out std_logic_vector(width_a - 1 downto 0);
      scanoutb : out std_logic_vector(width_b - 1 downto 0);
      signa : in std_logic := '0';
      signb : in std_logic := '0'
    );
  end component;

  component altmult_accum
    generic (
      accum_direction : string := "ADD";
      accum_sload_aclr : string := "ACLR3";
      accum_sload_reg : string := "CLOCK0";
      addnsub_aclr : string := "ACLR3";
      addnsub_reg : string := "CLOCK0";
      dedicated_multiplier_circuitry : string := "AUTO";
      input_aclr_a : string := "ACLR3";
      input_aclr_b : string := "ACLR3";
      input_reg_a : string := "CLOCK0";
      input_reg_b : string := "CLOCK0";
      input_source_a : string := "DATAA";
      input_source_b : string := "DATAB";
      intended_device_family : string := "unused";
      lpm_hint : string := "UNUSED";
      lpm_type : string := "altmult_accum";
      multiplier_aclr : string := "ACLR3";
      multiplier_reg : string := "CLOCK0";
      output_aclr : string := "ACLR3";
      output_reg : string := "CLOCK0";
      representation_a : string := "UNSIGNED";
      representation_b : string := "UNSIGNED";
      sign_aclr_a : string := "ACLR3";
      sign_aclr_b : string := "ACLR3";
      sign_reg_a : string := "CLOCK0";
      sign_reg_b : string := "CLOCK0";
      width_a : natural := 1;
      width_b : natural := 1;
      width_result : natural := 2
    );
    port (
      accum_sload : in std_logic := '0';
      aclr0 : in std_logic := '0';
      aclr1 : in std_logic := '0';
      aclr2 : in std_logic := '0';
      aclr3 : in std_logic := '0';
      addnsub : in std_logic := '1';
      clock0 : in std_logic := '1';
      clock1 : in std_logic := '1';
      clock2 : in std_logic := '1';
      clock3 : in std_logic := '1';
      dataa : in std_logic_vector(width_a - 1 downto 0);
      datab : in std_logic_vector(width_b - 1 downto 0);
      ena0 : in std_logic := '1';
      ena1 : in std_logic := '1';
      ena2 : in std_logic := '1';
      ena3 : in std_logic := '1';
      overflow : out std_logic;
      result : out std_logic_vector(width_result - 1 downto 0);
      scanouta : out std_logic_vector(width_a - 1 downto 0);
      scanoutb : out std_logic_vector(width_b - 1 downto 0);
      signa : in std_logic := '0';
      signb : in std_logic := '0'
    );
  end component;

  component altaccumulate
    generic (
      extra_latency : natural := 0;
      lpm_hint : string := "UNUSED";
      lpm_representation : string := "UNSIGNED";
      lpm_type : string := "altaccumulate";
      width_in : natural := 1;
      width_out : natural := 1
    );
    port (
      aclr : in std_logic := '0';
      add_sub : in std_logic := '1';
      cin : in std_logic := '0';
      clken : in std_logic := '1';
      clock : in std_logic;
      cout : out std_logic;
      data : in std_logic_vector(width_in - 1 downto 0);
      overflow : out std_logic;
      result : out std_logic_vector(width_out - 1 downto 0);
      sign_data : in std_logic := '0';
      sload : in std_logic := '0'
    );
  end component;

  component altsqrt
    generic (
      lpm_hint : string := "UNUSED";
      lpm_type : string := "altsqrt";
      pipeline : natural := 0;
      q_port_width : natural := 1;
      r_port_width : natural := 1;
      width : natural := 1
    );
    port (
      aclr : in std_logic := '0';
      clk : in std_logic := '1';
      ena : in std_logic := '1';
      q : out std_logic_vector(q_port_width - 1 downto 0);
      radical : in std_logic_vector(width - 1 downto 0);
      remainder : out std_logic_vector(r_port_width - 1 downto 0)
    );
  end component;

  component altlvds_rx
    generic (
      data_rate : string := "UNUSED";
      deserialization_factor : natural := 4;
      implement_in_les : string := "OFF";
      inclock_data_alignment : string := "EDGE_ALIGNED";
      inclock_period : natural := 0;
      input_data_rate : natural := 0;
      intended_device_family : string := "unused";
      lpm_hint : string := "UNUSED";
      lpm_type : string := "altlvds_rx";
      number_of_channels : natural := 1;
      port_rx_channel_data_align : string := "PORT_UNUSED";
      port_rx_data_align : string := "PORT_UNUSED";
      registered_output : string := "ON";
      use_external_pll : string := "OFF"
    );
    port (
      pll_areset : in std_logic := '0';
      rx_cda_max : out std_logic_vector(number_of_channels - 1 downto 0);
      rx_channel_data_align : in std_logic_vector(number_of_channels - 1 downto 0) := (others => '0');
      rx_coreclk : in std_logic_vector(number_of_channels - 1 downto 0) := (others => '1');
      rx_data_align : in std_logic := '0';
      rx_data_align_reset : in std_logic := '0';
      rx_deskew : in std_logic := '0';
      rx_divfwdclk : out std_logic_vector(number_of_channels - 1 downto 0);
      rx_dpa_locked : out std_logic_vector(number_of_channels - 1 downto 0);
      rx_enable : in std_logic := '1';
      rx_in : in std_logic_vector(number_of_channels - 1 downto 0);
      rx_inclock : in std_logic := '0';
      rx_locked : out std_logic;
      rx_out : out std_logic_vector(deserialization_factor * number_of_channels - 1 downto 0);
      rx_outclock : out std_logic;
      rx_pll_enable : in std_logic := '1';
      rx_reset : in std_logic_vector(number_of_channels - 1 downto 0) := (others => '0')
    );
  end component;

  component altlvds_tx
    generic (
      center_align_msb : string := "UNUSED";
      data_rate : string := "UNUSED";
      deserialization_factor : natural := 4;
      implement_in_les : string := "OFF";
      inclock_period : natural := 0;
      intended_device_family : string := "unused";
      lpm_hint : string := "UNUSED";
      lpm_type : string := "altlvds_tx";
      multi_clock : string := "OFF";
      number_of_channels : natural := 1;
      outclock_divide_by : natural := 1;
      outclock_phase_shift : natural := 0;
      outclock_resource : string := "AUTO";
      registered_input : string := "ON";
      use_external_pll : string := "OFF"
    );
    port (
      pll_areset : in std_logic := '0';
      sync_inclock : in std_logic := '0';
      tx_coreclock : out std_logic;
      tx_data_reset : in std_logic := '0';
      tx_enable : in std_logic := '1';
      tx_in : in std_logic_vector(deserialization_factor * number_of_channels - 1 downto 0);
      tx_inclock : in std_logic := '0';
      tx_locked : out std_logic;
      tx_out : out std_logic_vector(number_of_channels - 1 downto 0);
      tx_outclock : out std_logic;
      tx_pll_enable : in std_logic := '1';
      tx_syncclock : in std_logic := '0'
    );
  end component;

  component altiobuf_in
    generic (
      enable_bus_hold : string := "FALSE";
      intended_device_family : string := "unused";
      lpm_hint : string := "UNUSED";
      lpm_type : string := "altiobuf_in";
      number_of_channels : natural := 1;
      use_differential_mode : string := "FALSE";
      use_dynamic_termination_control : string := "FALSE";
      use_in_dynamic_delay_chain : string := "FALSE"
    );
    port (
      datain : in std_logic_vector(number_of_channels - 1 downto 0);
      datain_b : in std_logic_vector(number_of_channels - 1 downto 0) := (others => '0');
      dataout : out std_logic_vector(number_of_channels - 1 downto 0)
    );
  end component;

  component altiobuf_out
    generic (
      enable_bus_hold : string := "FALSE";
      intended_device_family : string := "unused";
      lpm_hint : string := "UNUSED";
      lpm_type : string := "altiobuf_out";
      number_of_channels : natural := 1;
      open_drain_output : string := "FALSE";
      use_differential_mode : string := "FALSE";
      use_oe : string := "FALSE";
      use_termination_control : string := "FALSE"
    );
    port (
      datain : in std_logic_vector(number_of_channels - 1 downto 0);
      dataout : out std_logic_vector(number_of_channels - 1 downto 0);
      dataout_b : out std_logic_vector(number_of_channels - 1 downto 0);
      oe : in std_logic_vector(number_of_channels - 1 downto 0) := (others => '1')
    );
  end component;

  component altiobuf_bidir
    generic (
      enable_bus_hold : string := "FALSE";
      intended_device_family : string := "unused";
      lpm_hint : string := "UNUSED";
      lpm_type : string := "altiobuf_bidir";
      number_of_channels : natural := 1;
      open_drain_output : string := "FALSE";
      use_differential_mode : string := "FALSE";
      use_dynamic_termination_control : string := "FALSE";
      use_termination_control : string := "FALSE"
    );
    port (
      datain : in std_logic_vector(number_of_channels - 1 downto 0);
      dataio : inout std_logic_vector(number_of_channels - 1 downto 0);
      dataio_b : inout std_logic_vector(number_of_channels - 1 downto 0);
      dataout : out std_logic_vector(number_of_channels - 1 downto 0);
      oe : in std_logic_vector(number_of_channels - 1 downto 0)
    );
  end component;

  component altera_std_synchronizer
    generic (
      depth : integer := 3
    );
    port (
      clk : in std_logic;
      din : in std_logic;
      dout : out std_logic;
      reset_n : in std_logic
    );
  end component;

  component altera_std_synchronizer_bundle
    generic (
      depth : integer := 3;
      width : integer := 1
    );
    port (
      clk : in std_logic;
      din : in std_logic_vector(width - 1 downto 0);
      dout : out std_logic_vector(width - 1 downto 0);
      reset_n : in std_logic
    );
  end component;

  component altsource_probe
    generic (
      enable_metastability : string := "NO";
      instance_id : string := "UNUSED";
      lpm_hint : string := "UNUSED";
      lpm_type : string := "altsource_probe";
      probe_width : natural := 1;
      sld_auto_instance_index : string := "YES";
      sld_instance_index : natural := 0;
      source_initial_value : string := "0";
      source_width : natural := 1
    );
    port (
      probe : in std_logic_vector(probe_width - 1 downto 0) := (others => '0');
      source : out std_logic_vector(source_width - 1 downto 0);
      source_clk : in std_logic := '0';
      source_ena : in std_logic := '1'
    );
  end component;

  component sld_virtual_jtag
    generic (
      lpm_hint : string := "UNUSED";
      lpm_type : string := "sld_virtual_jtag";
      sld_auto_instance_index : string := "YES";
      sld_instance_index : natural := 0;
      sld_ir_width : natural := 1;
      sld_sim_action : string := "UNUSED";
      sld_sim_n_scan : natural := 0;
      sld_sim_total_length : natural := 0
    );
    port (
      ir_in : out std_logic_vector(sld_ir_width - 1 downto 0);
      ir_out : in std_logic_vector(sld_ir_width - 1 downto 0) := (others => '0');
      tck : out std_logic;
      tdi : out std_logic;
      tdo : in std_logic := '0';
      tms : out std_logic;
      virtual_state_cdr : out std_logic;
      virtual_state_cir : out std_logic;
      virtual_state_e1dr : out std_logic;
      virtual_state_e2dr : out std_logic;
      virtual_state_pdr : out std_logic;
      virtual_state_sdr : out std_logic;
      virtual_state_udr : out std_logic;
      virtual_state_uir : out std_logic
    );
  end component;

end package altera_mf_components;
